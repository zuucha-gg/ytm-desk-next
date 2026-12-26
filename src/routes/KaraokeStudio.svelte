<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  import { invoke, isTauri } from '@tauri-apps/api/core';
  import {
    Award,
    Gauge,
    Loader2,
    Mic,
    MicOff,
    Music2,
    Repeat,
    RotateCcw,
    ShieldCheck,
    SlidersHorizontal,
    Sparkles,
    Volume2,
    X,
  } from '@lucide/svelte';
  import type { Translate } from '../i18n';

  type PitchBar = { start: number; end: number; midi: number };
  type KaraokePitchMap = {
    songId: string;
    hopSec: number;
    minMidi: number;
    maxMidi: number;
    frames: number[];
    bars: PitchBar[];
  };

  type TrailPoint = {
    t: number;
    midi: number;
    grade: 'perfect' | 'good' | 'off' | 'free';
    vib?: boolean;
  };

  type KaraokeSummarySnapshot = {
    songId: string;
    songTitle: string;
    songArtist: string;
    finalScore: number;
    rank: { grade: string; color: string; desc: string };
    axes: {
      pitch: number;
      timing: number;
      stability: number;
      vibrato: number;
      expression: number;
    };
    perfectCount: number;
    greatCount: number;
    goodCount: number;
    missCount: number;
    hitRate: number;
    maxCombo: number;
    vibratoCount: number;
    vibratoSecs: number;
    keyShift: number;
    tempo: number;
  };

  let {
    songId,
    title = '',
    artist = '',
    playing = false,
    lyricFrame = 0,
    duration = 0,
    pitchShift = 0,
    playbackSpeed = 1,
    aiKaraokeActive = false,
    vocalMix = 0,
    translate: t = (s: string) => s,
    onseek,
    onkeytempo,
    onvocalmix,
    onclose,
    onrestart,
  }: {
    songId: string;
    title?: string;
    artist?: string;
    playing: boolean;
    lyricFrame: number;
    duration?: number;
    pitchShift?: number;
    playbackSpeed?: number;
    aiKaraokeActive?: boolean;
    vocalMix?: number;
    translate?: Translate;
    onseek?: (sec: number) => void;
    onkeytempo?: (pitch?: number, speed?: number) => void;
    onvocalmix?: (ratio: number) => void;
    onclose: () => void;
    onrestart?: () => void;
  } = $props();

  const OCTAVE_STORAGE_KEY = 'ks-octave-forgive';
  const LATENCY_STORAGE_KEY = 'ks-latency-ms';
  function readStoredBool(key: string, fallback: boolean): boolean {
    try {
      const v = localStorage.getItem(key);
      if (v === '1') return true;
      if (v === '0') return false;
    } catch {}
    return fallback;
  }
  function readStoredLatency(): number {
    try {
      const n = Number(localStorage.getItem(LATENCY_STORAGE_KEY));
      if (Number.isFinite(n)) return Math.max(-200, Math.min(200, Math.round(n / 10) * 10));
    } catch {}
    return 80;
  }

  type DenoiseLevel = 'off' | 'standard' | 'strong';
  let denoise = $state<DenoiseLevel>('standard');
  let octaveForgive = $state(readStoredBool(OCTAVE_STORAGE_KEY, true));
  let latencyMs = $state(readStoredLatency());
  let localKeyShift = $state(0);
  let localTempo = $state(1);
  let guideMelodyOn = $state(false);
  let loopA = $state<number | null>(null);
  let loopB = $state<number | null>(null);
  let lastLoopSeekAt = 0;

  $effect(() => {
    localKeyShift = Math.max(-6, Math.min(6, Math.round(pitchShift)));
  });
  $effect(() => {
    localTempo = Number((playbackSpeed || 1).toFixed(2));
  });
  $effect(() => {
    try { localStorage.setItem(OCTAVE_STORAGE_KEY, octaveForgive ? '1' : '0'); } catch {}
  });
  $effect(() => {
    try { localStorage.setItem(LATENCY_STORAGE_KEY, String(latencyMs)); } catch {}
  });

  function applyKeyShift(next: number) {
    const clamped = Math.max(-6, Math.min(6, Math.round(next)));
    localKeyShift = clamped;
    if (onkeytempo) {
      onkeytempo(clamped, undefined);
    } else if (isTauri()) {
      void invoke('karaoke_set_key_tempo', { pitch: clamped }).catch(() => {});
    }
  }
  function applyTempo(next: number) {
    const clamped = Math.max(0.75, Math.min(1.25, Math.round(next * 100) / 100));
    localTempo = clamped;
    if (onkeytempo) {
      onkeytempo(undefined, clamped);
    } else if (isTauri()) {
      void invoke('karaoke_set_key_tempo', { speed: clamped }).catch(() => {});
    }
  }
  function setLoopPointA() {
    const sec = Math.max(0, lyricFrame);
    loopA = sec;
    if (loopB !== null && loopB <= sec + 1.0) loopB = null;
  }
  function setLoopPointB() {
    const sec = Math.max(0, lyricFrame);
    if (loopA === null) {
      loopA = Math.max(0, sec - 8);
    }
    if (sec > loopA + 1.0) {
      loopB = sec;
    }
  }
  function clearLoop() {
    loopA = null;
    loopB = null;
  }
  function fmtSec(sec: number): string {
    const s = Math.max(0, Math.floor(sec));
    return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
  }

  let loading = $state(false);
  let loadError = $state('');
  let pitchMap = $state<KaraokePitchMap | null>(null);
  let loadedSongId = '';
  let loadedTitle = '';
  let loadedArtist = '';
  let summaryShownForSong = '';
  let lastSummary = $state<KaraokeSummarySnapshot | null>(null);

  // Mic & 3-layer denoise pipeline state
  let micActive = $state(false);
  let micError = $state('');
  let micDevices = $state<{ deviceId: string; label: string }[]>([]);
  let selectedMicId = $state('');
  let calibratingNoise = $state(false);
  let noiseFloor = $state(0.015);
  let micLevel = $state(0);
  let noiseGated = $state(false);
  let liveNoteName = $state('--');
  let pitchTendency = $state<'' | 'sharp' | 'exact' | 'flat'>('');

  // Live 5-axis scoring & vibrato state
  let scoreTotal = $state(0);
  let scorePitch = $state(0);
  let scoreTiming = $state(0);
  let scoreStability = $state(0);
  let scoreVibrato = $state(0);
  let scoreExpression = $state(0);
  let vibratoActive = $state(false);
  let vibratoCount = $state(0);
  let vibratoSec = $state(0);
  let combo = $state(0);
  let maxCombo = $state(0);
  let lastBadge = $state<'' | 'PERFECT' | 'GREAT' | 'GOOD' | 'MISS'>('');
  let perfectCount = $state(0);
  let greatCount = $state(0);
  let goodCount = $state(0);
  let missCount = $state(0);
  let showSummary = $state(false);

  // Internal scoring accumulators
  let scoredFrames = $state(0);
  let pitchAcc = 0;
  let timingHits = 0;
  let totalExpectedFrames = 0;
  let stabilityAcc = 0;
  let stabilitySamples = 0;
  let rmsMin = Infinity;
  let rmsMax = 0;
  let sustainHits = 0;
  let lastEvalSec = -1;
  let prevUserMidi = 0;
  let wasVibrato = false;
  let lastVibratoBurstAt = -10;
  const vibBuf: { t: number; midi: number }[] = [];
  const micMidiWindow: number[] = [];
  const trail: TrailPoint[] = [];
  const barHitProgress = new Map<number, number>();

  // Guide Melody Synth (Web Audio)
  let synthCtx: AudioContext | null = null;
  let synthOsc: OscillatorNode | null = null;
  let synthGain: GainNode | null = null;

  function ensureGuideSynth() {
    if (synthCtx && synthOsc && synthGain) return;
    try {
      const ctx = new AudioContext();
      const osc = ctx.createOscillator();
      const lpf = ctx.createBiquadFilter();
      const gain = ctx.createGain();
      osc.type = 'triangle';
      osc.frequency.value = 440;
      lpf.type = 'lowpass';
      lpf.frequency.value = 1800;
      gain.gain.value = 0;
      osc.connect(lpf);
      lpf.connect(gain);
      gain.connect(ctx.destination);
      osc.start();
      synthCtx = ctx;
      synthOsc = osc;
      synthGain = gain;
    } catch {}
  }

  function muteGuideSynth() {
    if (synthCtx && synthGain) {
      try { synthGain.gain.setTargetAtTime(0, synthCtx.currentTime, 0.03); } catch {}
    }
  }

  function stopGuideSynth() {
    if (synthOsc) {
      try { synthOsc.stop(); } catch {}
      synthOsc = null;
    }
    if (synthCtx) {
      try { void synthCtx.close(); } catch {}
      synthCtx = null;
    }
    synthGain = null;
  }

  function updateGuideSynth(refMidi: number) {
    if (!guideMelodyOn || !playing || refMidi <= 0) {
      muteGuideSynth();
      return;
    }
    ensureGuideSynth();
    if (!synthCtx || !synthOsc || !synthGain) return;
    if (synthCtx.state === 'suspended') {
      void synthCtx.resume().catch(() => {});
    }
    const freq = 440 * Math.pow(2, (refMidi - 69) / 12);
    const now = synthCtx.currentTime;
    synthOsc.frequency.setTargetAtTime(freq, now, 0.02);
    synthGain.gain.setTargetAtTime(0.085, now, 0.03);
  }

  $effect(() => {
    if (!guideMelodyOn || !playing) {
      muteGuideSynth();
    }
  });

  let canvasEl = $state<HTMLCanvasElement | null>(null);
  let rafId = 0;
  let audioCtx: AudioContext | null = null;
  let mediaStream: MediaStream | null = null;
  let analyser: AnalyserNode | null = null;
  let timeBuf: Float32Array<ArrayBuffer> | null = null;
  let hpFilter: BiquadFilterNode | null = null;
  let notchFilter: BiquadFilterNode | null = null;
  let lpFilter: BiquadFilterNode | null = null;

  const NOTE_NAMES = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];
  function midiToName(m: number): string {
    if (!Number.isFinite(m) || m < 24 || m > 108) return '--';
    const r = Math.round(m);
    return `${NOTE_NAMES[((r % 12) + 12) % 12]}${Math.floor(r / 12) - 1}`;
  }

  function rankFor(score: number): { grade: string; color: string; desc: string } {
    if (score >= 95) return { grade: 'SSS', color: '#facc15', desc: t('天籁主唱级表现！') };
    if (score >= 90) return { grade: 'SS', color: '#34d399', desc: t('音准极佳，情绪饱满！') };
    if (score >= 82) return { grade: 'S', color: '#38bdf8', desc: t('表现亮眼，稳稳拿捏！') };
    if (score >= 72) return { grade: 'A', color: '#a78bfa', desc: t('整体流畅，个别高音可再稳一点') };
    if (score >= 60) return { grade: 'B', color: '#fb923c', desc: t('节奏不错，多练几遍更稳') };
    return { grade: 'C', color: '#f87171', desc: t('建议开启 20% 导唱跟练熟悉旋律') };
  }

  function captureSummarySnapshot(
    forSongId = loadedSongId || songId,
    forTitle = loadedTitle || title,
    forArtist = loadedArtist || artist,
  ): KaraokeSummarySnapshot {
    const hitCount = perfectCount + greatCount + goodCount;
    const hitRate = scoredFrames > 0 ? Math.round((hitCount / scoredFrames) * 100) : 0;
    return {
      songId: forSongId,
      songTitle: forTitle,
      songArtist: forArtist,
      finalScore: scoreTotal,
      rank: rankFor(scoreTotal),
      axes: {
        pitch: scorePitch,
        timing: scoreTiming,
        stability: scoreStability,
        vibrato: scoreVibrato,
        expression: scoreExpression,
      },
      perfectCount,
      greatCount,
      goodCount,
      missCount,
      hitRate,
      maxCombo,
      vibratoCount,
      vibratoSecs: vibratoSec,
      keyShift: localKeyShift,
      tempo: localTempo,
    };
  }

  function openSummaryFromCurrent(
    forSongId = loadedSongId || songId,
    forTitle = loadedTitle || title,
    forArtist = loadedArtist || artist,
  ) {
    lastSummary = captureSummarySnapshot(forSongId, forTitle, forArtist);
    if (forSongId) summaryShownForSong = forSongId;
    showSummary = true;
  }

  function resetScoring() {
    scoreTotal = 0;
    scorePitch = 0;
    scoreTiming = 0;
    scoreStability = 0;
    scoreVibrato = 0;
    scoreExpression = 0;
    vibratoActive = false;
    vibratoCount = 0;
    vibratoSec = 0;
    pitchTendency = '';
    combo = 0;
    maxCombo = 0;
    lastBadge = '';
    perfectCount = 0;
    greatCount = 0;
    goodCount = 0;
    missCount = 0;
    scoredFrames = 0;
    pitchAcc = 0;
    timingHits = 0;
    totalExpectedFrames = 0;
    stabilityAcc = 0;
    stabilitySamples = 0;
    rmsMin = Infinity;
    rmsMax = 0;
    sustainHits = 0;
    lastEvalSec = -1;
    prevUserMidi = 0;
    wasVibrato = false;
    lastVibratoBurstAt = -10;
    vibBuf.length = 0;
    trail.length = 0;
    barHitProgress.clear();
  }

  async function loadPitchMap(id: string) {
    if (!id || !isTauri()) return;
    // Freeze the completed song's summary before switching tracks if the user sang enough
    if (loadedSongId && loadedSongId !== id && scoredFrames >= 12 && summaryShownForSong !== loadedSongId) {
      openSummaryFromCurrent(loadedSongId, loadedTitle, loadedArtist);
    }
    loadedSongId = id;
    loadedTitle = title;
    loadedArtist = artist;
    summaryShownForSong = '';
    loading = true;
    loadError = '';
    pitchMap = null;
    clearLoop();
    resetScoring();
    try {
      pitchMap = await invoke<KaraokePitchMap>('karaoke_pitch_map', { songId: id });
    } catch (e) {
      loadError = String(e);
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    const id = songId;
    if (id && id !== loadedSongId) {
      void loadPitchMap(id);
    } else if (id === loadedSongId) {
      if (title) loadedTitle = title;
      if (artist) loadedArtist = artist;
    }
  });

  function updateFilterChain() {
    if (!audioCtx || !hpFilter || !notchFilter || !lpFilter) return;
    const now = audioCtx.currentTime;
    if (denoise === 'off') {
      hpFilter.frequency.setTargetAtTime(20, now, 0.03);
      notchFilter.gain.setTargetAtTime(0, now, 0.03);
      lpFilter.frequency.setTargetAtTime(18000, now, 0.03);
    } else if (denoise === 'standard') {
      hpFilter.frequency.setTargetAtTime(85, now, 0.03);
      notchFilter.Q.setTargetAtTime(8, now, 0.03);
      lpFilter.frequency.setTargetAtTime(4500, now, 0.03);
    } else {
      hpFilter.frequency.setTargetAtTime(120, now, 0.03);
      notchFilter.Q.setTargetAtTime(10, now, 0.03);
      lpFilter.frequency.setTargetAtTime(3300, now, 0.03);
    }
  }

  async function refreshMicDevices() {
    try {
      const list = await navigator.mediaDevices.enumerateDevices();
      micDevices = list
        .filter(d => d.kind === 'audioinput')
        .map((d, i) => ({ deviceId: d.deviceId, label: d.label || `${t('麦克风')} ${i + 1}` }));
    } catch {}
  }

  async function stopMic() {
    micActive = false;
    micLevel = 0;
    liveNoteName = '--';
    if (mediaStream) {
      mediaStream.getTracks().forEach(tr => tr.stop());
      mediaStream = null;
    }
    if (audioCtx) {
      try { await audioCtx.close(); } catch {}
      audioCtx = null;
    }
    analyser = null;
    hpFilter = null;
    notchFilter = null;
    lpFilter = null;
  }

  async function startMic() {
    micError = '';
    await stopMic();
    try {
      const constraints: MediaStreamConstraints = {
        audio: {
          deviceId: selectedMicId ? { exact: selectedMicId } : undefined,
          echoCancellation: true,
          noiseSuppression: denoise !== 'off',
          autoGainControl: false,
          channelCount: 1,
        },
        video: false,
      };
      mediaStream = await navigator.mediaDevices.getUserMedia(constraints);
      await refreshMicDevices();
      audioCtx = new AudioContext();
      const src = audioCtx.createMediaStreamSource(mediaStream);

      // Layer 2: Vocal bandpass + hum notch + soft compressor
      hpFilter = audioCtx.createBiquadFilter();
      hpFilter.type = 'highpass';
      hpFilter.Q.value = 0.707;

      notchFilter = audioCtx.createBiquadFilter();
      notchFilter.type = 'notch';
      notchFilter.frequency.value = 50;
      notchFilter.Q.value = 8;

      lpFilter = audioCtx.createBiquadFilter();
      lpFilter.type = 'lowpass';
      lpFilter.Q.value = 0.707;

      const comp = audioCtx.createDynamicsCompressor();
      comp.threshold.value = -24;
      comp.ratio.value = 3;
      comp.attack.value = 0.005;
      comp.release.value = 0.12;

      analyser = audioCtx.createAnalyser();
      analyser.fftSize = 2048;
      analyser.smoothingTimeConstant = 0.0;
      timeBuf = new Float32Array(new ArrayBuffer(analyser.fftSize * 4));

      src.connect(hpFilter);
      hpFilter.connect(notchFilter);
      notchFilter.connect(lpFilter);
      lpFilter.connect(comp);
      comp.connect(analyser);

      updateFilterChain();
      micActive = true;
    } catch (e) {
      micError = t('无法打开麦克风，请检查系统麦克风权限');
      void e;
    }
  }

  async function setDenoiseMode(next: DenoiseLevel) {
    const needRestart = (denoise === 'off') !== (next === 'off');
    denoise = next;
    updateFilterChain();
    if (micActive && needRestart) {
      await startMic();
    }
  }

  function calibrateNoiseFloor() {
    if (!micActive || !analyser || !timeBuf || calibratingNoise) return;
    calibratingNoise = true;
    let sum = 0;
    let cnt = 0;
    const sample = () => {
      if (!analyser || !timeBuf) { calibratingNoise = false; return; }
      analyser.getFloatTimeDomainData(timeBuf);
      let sq = 0;
      for (let i = 0; i < timeBuf.length; i++) sq += timeBuf[i] * timeBuf[i];
      sum += Math.sqrt(sq / timeBuf.length);
      cnt++;
      if (cnt < 20) {
        setTimeout(sample, 35);
      } else {
        noiseFloor = Math.max(0.006, Math.min(0.12, (sum / cnt) * 1.15));
        calibratingNoise = false;
      }
    };
    sample();
  }

  // Real-time McLeod Pitch Method (MPM) on mic time-domain buffer
  function detectMicPitch(): { midi: number; rms: number; gated: boolean } {
    if (!micActive || !analyser || !timeBuf || !audioCtx) {
      return { midi: 0, rms: 0, gated: true };
    }
    analyser.getFloatTimeDomainData(timeBuf);
    const n = timeBuf.length;
    let mean = 0;
    for (let i = 0; i < n; i++) mean += timeBuf[i];
    mean /= n;
    let energy = 0;
    for (let i = 0; i < n; i++) {
      const v = timeBuf[i] - mean;
      energy += v * v;
    }
    const rms = Math.sqrt(energy / n);
    micLevel = Math.min(1, rms * 6.5);

    // Layer 3: Adaptive noise floor gate
    const gateMult = denoise === 'strong' ? 2.4 : denoise === 'standard' ? 1.65 : 1.05;
    const threshold = Math.max(0.008, noiseFloor * gateMult);
    if (rms < threshold) {
      // Gently track ambient floor when quiet
      if (rms > 0.001 && !calibratingNoise) {
        noiseFloor = noiseFloor * 0.992 + rms * 0.008;
      }
      return { midi: 0, rms, gated: true };
    }

    const sr = audioCtx.sampleRate;
    const minLag = Math.max(20, Math.floor(sr / 1050));
    const maxLag = Math.min(Math.floor(n * 0.55), Math.ceil(sr / 80));
    const half = Math.floor(n / 2);

    let passedZero = false;
    let bestTau = 0;
    let bestVal = 0;
    const peaks: [number, number][] = [];
    const nsdfVals = new Float32Array(maxLag + 2);

    for (let tau = 1; tau <= maxLag + 1; tau++) {
      let acf = 0;
      let m = 0;
      for (let i = 0; i < half; i++) {
        const a = timeBuf[i] - mean;
        const b = timeBuf[i + tau] - mean;
        acf += a * b;
        m += a * a + b * b;
      }
      const val = m > 1e-8 ? (2 * acf) / m : 0;
      nsdfVals[tau] = val;
      if (tau <= maxLag) {
        if (!passedZero) {
          if (val <= 0) passedZero = true;
          continue;
        }
        if (val > 0) {
          if (tau >= minLag && val > bestVal) {
            bestVal = val;
            bestTau = tau;
          }
        } else if (bestTau > 0) {
          peaks.push([bestTau, bestVal]);
          bestTau = 0;
          bestVal = 0;
        }
      }
    }
    if (bestTau > 0) peaks.push([bestTau, bestVal]);

    let maxPeak = 0;
    for (const [, v] of peaks) if (v > maxPeak) maxPeak = v;
    const minClarity = denoise === 'strong' ? 0.66 : 0.58;
    if (maxPeak < minClarity) return { midi: 0, rms, gated: false };

    const pick = peaks.find(([, v]) => v >= maxPeak * 0.85);
    if (!pick) return { midi: 0, rms, gated: false };
    const tau = pick[0];
    const y0 = nsdfVals[tau - 1] ?? 0;
    const y1 = nsdfVals[tau] ?? 0;
    const y2 = nsdfVals[tau + 1] ?? 0;
    const denom = y0 - 2 * y1 + y2;
    const delta = Math.abs(denom) > 1e-6 ? Math.max(-0.5, Math.min(0.5, (0.5 * (y0 - y2)) / denom)) : 0;
    const freq = sr / (tau + delta);
    const midi = 69 + 12 * Math.log2(freq / 440);
    if (midi < 36 || midi > 88) return { midi: 0, rms, gated: false };
    return { midi, rms, gated: false };
  }

  function signedPitchDelta(userMidi: number, refMidi: number): number {
    let best = userMidi - refMidi;
    if (octaveForgive) {
      for (const shift of [-12, 12]) {
        const cand = userMidi + shift - refMidi;
        if (Math.abs(cand) < Math.abs(best)) best = cand;
      }
    }
    return best;
  }

  function detectVibratoNow(nowSec: number): boolean {
    while (vibBuf.length && nowSec - vibBuf[0].t > 0.65) vibBuf.shift();
    if (vibBuf.length < 7) return false;
    const span = vibBuf[vibBuf.length - 1].t - vibBuf[0].t;
    if (span < 0.35) return false;
    let sum = 0;
    let minM = Infinity;
    let maxM = -Infinity;
    for (const p of vibBuf) {
      sum += p.midi;
      if (p.midi < minM) minM = p.midi;
      if (p.midi > maxM) maxM = p.midi;
    }
    const amp = (maxM - minM) / 2;
    if (amp < 0.25 || amp > 1.6) return false;
    const mean = sum / vibBuf.length;
    let crossings = 0;
    let prevSign = 0;
    for (const p of vibBuf) {
      const d = p.midi - mean;
      const sign = d > 0.06 ? 1 : d < -0.06 ? -1 : 0;
      if (sign !== 0 && prevSign !== 0 && sign !== prevSign) crossings++;
      if (sign !== 0) prevSign = sign;
    }
    const freqHz = (crossings / 2) / span;
    return freqHz >= 4.5 && freqHz <= 8.0;
  }

  function sampleRefMidi(map: KaraokePitchMap, sec: number): { midi: number; barIdx: number } {
    const tAdj = sec - latencyMs / 1000;
    // Check tolerance window +-120ms for fair singing timing
    for (let i = 0; i < map.bars.length; i++) {
      const b = map.bars[i];
      if (tAdj >= b.start - 0.12 && tAdj <= b.end + 0.12) {
        return { midi: b.midi + localKeyShift, barIdx: i };
      }
      if (b.start > tAdj + 0.2) break;
    }
    return { midi: 0, barIdx: -1 };
  }

  function radarPolygonPoints(values: number[], radius = 64, cx = 100, cy = 96): string {
    return values
      .map((val, idx) => {
        const angle = -Math.PI / 2 + (idx * 2 * Math.PI) / 5;
        const r = (Math.max(0, Math.min(100, val)) / 100) * radius;
        return `${(cx + Math.cos(angle) * r).toFixed(1)},${(cy + Math.sin(angle) * r).toFixed(1)}`;
      })
      .join(' ');
  }

  function radarVertex(idx: number, radius: number, cx = 100, cy = 96): { x: number; y: number } {
    const angle = -Math.PI / 2 + (idx * 2 * Math.PI) / 5;
    return { x: cx + Math.cos(angle) * radius, y: cy + Math.sin(angle) * radius };
  }

  function stepRender() {
    rafId = 0;
    if (document.hidden) return;
    const nowSec = lyricFrame;
    const map = pitchMap;

    // Detect mic pitch & smooth over 3 frames
    const det = detectMicPitch();
    noiseGated = det.gated;
    let userMidi = 0;
    if (det.midi > 0) {
      micMidiWindow.push(det.midi);
      if (micMidiWindow.length > 3) micMidiWindow.shift();
      const sorted = [...micMidiWindow].sort((a, b) => a - b);
      userMidi = sorted[Math.floor(sorted.length / 2)];
      liveNoteName = midiToName(userMidi);
    } else {
      micMidiWindow.length = 0;
      liveNoteName = '--';
    }

    // A-B loop practice seek-back
    if (playing && loopA !== null && loopB !== null && loopB > loopA + 1.0 && nowSec >= loopB) {
      const wallNow = performance.now();
      if (wallNow - lastLoopSeekAt > 600) {
        lastLoopSeekAt = wallNow;
        onseek?.(loopA);
      }
    }

    // Guide Melody Synth follows active target note cleanly
    if (map && playing) {
      const activeGuide = sampleRefMidi(map, nowSec + latencyMs / 1000);
      updateGuideSynth(activeGuide.midi);
    } else {
      muteGuideSynth();
    }

    // Score update at ~20Hz while playing
    if (map && playing && nowSec >= 0 && Math.abs(nowSec - lastEvalSec) >= 0.048) {
      const dt = lastEvalSec >= 0 ? Math.min(0.15, Math.max(0.02, nowSec - lastEvalSec)) : 0.05;
      if (nowSec < lastEvalSec - 2.0 && !(loopA !== null && loopB !== null)) {
        // User rewound song (outside A-B loop) -> reset cleanly
        resetScoring();
      }
      lastEvalSec = nowSec;
      const { midi: refMidi, barIdx } = sampleRefMidi(map, nowSec);
      if (refMidi > 0) {
        totalExpectedFrames++;
        if (userMidi > 0) {
          timingHits++;
          const signedDiff = signedPitchDelta(userMidi, refMidi);
          const diff = Math.abs(signedDiff);
          pitchTendency = diff <= 0.35 ? 'exact' : signedDiff > 0 ? 'sharp' : 'flat';
          scoredFrames++;
          let frameScore = 0;
          let grade: TrailPoint['grade'] = 'off';
          if (diff <= 0.65) {
            frameScore = 1.0;
            grade = 'perfect';
            perfectCount++;
            combo++;
            lastBadge = 'PERFECT';
          } else if (diff <= 1.1) {
            frameScore = 0.85;
            grade = 'good';
            greatCount++;
            combo++;
            lastBadge = 'GREAT';
          } else if (diff <= 1.65) {
            frameScore = 0.62;
            grade = 'good';
            goodCount++;
            combo++;
            lastBadge = 'GOOD';
          } else {
            frameScore = Math.max(0.1, 0.45 - (diff - 1.65) * 0.12);
            grade = 'off';
            missCount++;
            combo = 0;
            lastBadge = 'MISS';
          }
          if (combo > maxCombo) maxCombo = combo;
          pitchAcc += frameScore;
          if (barIdx >= 0 && (grade === 'perfect' || grade === 'good')) {
            const prev = barHitProgress.get(barIdx) ?? 0;
            barHitProgress.set(barIdx, Math.min(1, prev + 0.14));
            sustainHits++;
          }

          // Dynamic RMS range tracking for Expression axis
          if (det.rms > 0.004) {
            if (det.rms < rmsMin) rmsMin = det.rms;
            if (det.rms > rmsMax) rmsMax = det.rms;
          }

          // Real-time Vibrato detection on sustained notes
          vibBuf.push({ t: nowSec, midi: userMidi });
          const isVib = grade !== 'off' && detectVibratoNow(nowSec);
          vibratoActive = isVib;
          if (isVib) {
            vibratoSec = Math.round((vibratoSec + dt) * 100) / 100;
            if (!wasVibrato && nowSec - lastVibratoBurstAt > 0.4) {
              vibratoCount++;
              lastVibratoBurstAt = nowSec;
            }
          }
          wasVibrato = isVib;

          if (prevUserMidi > 0) {
            const jitter = Math.abs(userMidi - prevUserMidi);
            // Don't penalize controlled vibrato on the stability axis
            const stabSample = isVib ? 0.96 : Math.max(0, 1 - jitter / 2.2);
            stabilityAcc += stabSample;
            stabilitySamples++;
          }
          prevUserMidi = userMidi;
          // Shift display midi by octave to align nicely onto the reference bar lane when octaveForgive is on
          let drawMidi = userMidi;
          if (octaveForgive) {
            if (Math.abs(userMidi + 12 - refMidi) < Math.abs(userMidi - refMidi)) drawMidi = userMidi + 12;
            else if (Math.abs(userMidi - 12 - refMidi) < Math.abs(userMidi - refMidi)) drawMidi = userMidi - 12;
          }
          trail.push({ t: nowSec, midi: drawMidi, grade, vib: isVib });
        } else {
          prevUserMidi = 0;
          combo = 0;
          pitchTendency = '';
          vibratoActive = false;
          wasVibrato = false;
          vibBuf.length = 0;
        }

        const pScore = scoredFrames > 0 ? (pitchAcc / scoredFrames) * 100 : 0;
        const tScore = totalExpectedFrames > 0 ? Math.min(100, (timingHits / totalExpectedFrames) * 106) : 0;
        const sScore = stabilitySamples > 0 ? (stabilityAcc / stabilitySamples) * 100 : pScore;
        const vScore = scoredFrames > 0
          ? Math.min(100, 62 + Math.min(24, vibratoCount * 6) + Math.min(14, vibratoSec * 3.5))
          : 0;
        const dynRatio = rmsMax > 0 && rmsMin < Infinity ? Math.min(1, (rmsMax - rmsMin) / 0.14) : 0.35;
        const sustainRatio = scoredFrames > 0 ? Math.min(1, sustainHits / scoredFrames) : 0;
        const eScore = scoredFrames > 0 ? Math.min(100, (dynRatio * 42 + sustainRatio * 58)) : 0;
        scorePitch = Math.round(pScore * 10) / 10;
        scoreTiming = Math.round(tScore * 10) / 10;
        scoreStability = Math.round(sScore * 10) / 10;
        scoreVibrato = Math.round(vScore * 10) / 10;
        scoreExpression = Math.round(eScore * 10) / 10;
        scoreTotal = Math.round((pScore * 0.48 + tScore * 0.20 + sScore * 0.14 + vScore * 0.08 + eScore * 0.10) * 10) / 10;
      } else if (userMidi > 0) {
        pitchTendency = '';
        vibratoActive = false;
        wasVibrato = false;
        vibBuf.length = 0;
        trail.push({ t: nowSec, midi: userMidi, grade: 'free' });
      } else {
        pitchTendency = '';
        vibratoActive = false;
        wasVibrato = false;
        vibBuf.length = 0;
      }

      // Trim old trail points (> 2s behind playhead)
      while (trail.length && trail[0].t < nowSec - 2.0) trail.shift();

      // Auto-open frozen summary near end of song if user sang enough
      if (duration > 15 && nowSec >= duration - 1.2 && scoredFrames >= 12 && summaryShownForSong !== loadedSongId) {
        openSummaryFromCurrent(loadedSongId, loadedTitle, loadedArtist);
      }
    }

    // Draw 60fps scrolling Pitch Graph
    const canvas = canvasEl;
    if (canvas) {
      const ctx = canvas.getContext('2d');
      if (ctx) {
        const dpr = Math.min(window.devicePixelRatio || 1, 2);
        const w = canvas.clientWidth || 720;
        const h = canvas.clientHeight || 190;
        if (canvas.width !== Math.round(w * dpr) || canvas.height !== Math.round(h * dpr)) {
          canvas.width = Math.round(w * dpr);
          canvas.height = Math.round(h * dpr);
        }
        ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
        ctx.clearRect(0, 0, w, h);

        const minM = (map?.minMidi ?? 48) + localKeyShift;
        const maxM = Math.max(minM + 14, (map?.maxMidi ?? 74) + localKeyShift);
        const spanM = maxM - minM;
        const midiToY = (m: number) => h - 18 - ((Math.max(minM, Math.min(maxM, m)) - minM) / spanM) * (h - 36);

        const windowPast = 1.2;
        const windowFuture = 3.8;
        const windowSpan = windowPast + windowFuture;
        const playheadX = w * (windowPast / windowSpan);
        const secToX = (sec: number) => ((sec - (nowSec - windowPast)) / windowSpan) * w;

        // Horizontal semitone grid lines
        ctx.lineWidth = 1;
        for (let m = Math.ceil(minM); m <= Math.floor(maxM); m++) {
          const isC = m % 12 === 0;
          const isGuide = m % 4 === 0 || isC;
          if (!isGuide) continue;
          const y = midiToY(m);
          ctx.strokeStyle = isC ? 'rgba(255,255,255,0.16)' : 'rgba(255,255,255,0.06)';
          ctx.beginPath();
          ctx.moveTo(0, y);
          ctx.lineTo(w, y);
          ctx.stroke();
          if (isC) {
            ctx.fillStyle = 'rgba(255,255,255,0.36)';
            ctx.font = '600 10px "Segoe UI", sans-serif';
            ctx.fillText(midiToName(m), 6, y - 3);
          }
        }

        // Subtle A-B loop region & markers on timeline
        if (loopA !== null) {
          const ax = secToX(loopA);
          const bx = loopB !== null ? secToX(loopB) : null;
          if (bx !== null && bx > ax) {
            ctx.fillStyle = 'rgba(56, 189, 248, 0.10)';
            ctx.fillRect(Math.max(0, ax), 0, Math.min(w, bx) - Math.max(0, ax), h);
          }
          for (const [markerX, label] of [[ax, 'A'], ...(bx !== null ? [[bx, 'B']] : [])] as [number, string][]) {
            if (markerX >= -10 && markerX <= w + 10) {
              ctx.save();
              ctx.setLineDash([4, 4]);
              ctx.strokeStyle = 'rgba(56, 189, 248, 0.85)';
              ctx.lineWidth = 1.5;
              ctx.beginPath();
              ctx.moveTo(markerX, 0);
              ctx.lineTo(markerX, h);
              ctx.stroke();
              ctx.setLineDash([]);
              ctx.fillStyle = '#38bdf8';
              ctx.font = '700 10px "Segoe UI", sans-serif';
              ctx.fillText(label, markerX + 4, 12);
              ctx.restore();
            }
          }
        }

        // Reference vocal pitch bars
        if (map) {
          const barH = Math.max(8, Math.min(14, (h - 36) / spanM * 1.15));
          for (let i = 0; i < map.bars.length; i++) {
            const b = map.bars[i];
            if (b.end < nowSec - windowPast - 0.1) continue;
            if (b.start > nowSec + windowFuture + 0.1) break;
            const x1 = secToX(b.start);
            const x2 = secToX(b.end);
            const bw = Math.max(6, x2 - x1);
            const y = midiToY(b.midi + localKeyShift) - barH * 0.5;
            const hit = barHitProgress.get(i) ?? 0;

            ctx.fillStyle = 'rgba(255, 255, 255, 0.22)';
            ctx.beginPath();
            ctx.roundRect(x1, y, bw, barH, 999);
            ctx.fill();

            if (hit > 0) {
              const grad = ctx.createLinearGradient(x1, y, x1 + bw, y);
              grad.addColorStop(0, '#10b981');
              grad.addColorStop(1, '#facc15');
              ctx.fillStyle = grad;
              ctx.beginPath();
              ctx.roundRect(x1, y, bw * Math.min(1, hit + 0.25), barH, 999);
              ctx.fill();
            }

            ctx.strokeStyle = hit > 0.3 ? 'rgba(52, 211, 153, 0.9)' : 'rgba(255,255,255,0.35)';
            ctx.lineWidth = 1;
            ctx.beginPath();
            ctx.roundRect(x1, y, bw, barH, 999);
            ctx.stroke();
          }
        }

        // Glowing Playhead Line
        const headGrad = ctx.createLinearGradient(playheadX, 0, playheadX, h);
        headGrad.addColorStop(0, 'rgba(30, 215, 96, 0.1)');
        headGrad.addColorStop(0.5, 'rgba(30, 215, 96, 0.95)');
        headGrad.addColorStop(1, 'rgba(30, 215, 96, 0.1)');
        ctx.strokeStyle = headGrad;
        ctx.lineWidth = 2;
        ctx.beginPath();
        ctx.moveTo(playheadX, 0);
        ctx.lineTo(playheadX, h);
        ctx.stroke();

        // User's live singing pitch trail (with vibrato shimmer glow)
        for (let i = 1; i < trail.length; i++) {
          const p0 = trail[i - 1];
          const p1 = trail[i];
          if (p1.t - p0.t > 0.18) continue;
          const x0 = secToX(p0.t);
          const y0 = midiToY(p0.midi);
          const x1 = secToX(p1.t);
          const y1 = midiToY(p1.midi);
          ctx.save();
          if (p1.vib) {
            ctx.shadowColor = '#c084fc';
            ctx.shadowBlur = 12;
            ctx.strokeStyle = '#e879f9';
            ctx.lineWidth = 5;
          } else {
            ctx.strokeStyle =
              p1.grade === 'perfect' ? '#22c55e'
                : p1.grade === 'good' ? '#facc15'
                : p1.grade === 'off' ? '#f87171'
                : '#38bdf8';
            ctx.lineWidth = 4;
          }
          ctx.lineCap = 'round';
          ctx.beginPath();
          ctx.moveTo(x0, y0);
          ctx.lineTo(x1, y1);
          ctx.stroke();
          ctx.restore();
        }

        // Current vocal glowing orb at playhead
        if (userMidi > 0) {
          let orbMidi = userMidi;
          if (map && octaveForgive) {
            const { midi: refM } = sampleRefMidi(map, nowSec);
            if (refM > 0) {
              if (Math.abs(userMidi + 12 - refM) < Math.abs(userMidi - refM)) orbMidi = userMidi + 12;
              else if (Math.abs(userMidi - 12 - refM) < Math.abs(userMidi - refM)) orbMidi = userMidi - 12;
            }
          }
          const cy = midiToY(orbMidi);
          ctx.save();
          ctx.shadowColor = lastBadge === 'PERFECT' ? '#22c55e' : lastBadge === 'MISS' ? '#f87171' : '#38bdf8';
          ctx.shadowBlur = 16;
          ctx.fillStyle = '#ffffff';
          ctx.beginPath();
          ctx.arc(playheadX, cy, 6, 0, Math.PI * 2);
          ctx.fill();
          ctx.restore();
        }
      }
    }

    rafId = requestAnimationFrame(stepRender);
  }

  function onWindowKeydown(e: KeyboardEvent) {
    if (showSummary && e.key === 'Escape' && !e.defaultPrevented && !e.isComposing) {
      e.preventDefault();
      e.stopPropagation();
      showSummary = false;
    }
  }

  onMount(() => {
    void refreshMicDevices();
    rafId = requestAnimationFrame(stepRender);
    window.addEventListener('keydown', onWindowKeydown, true);
  });

  onDestroy(() => {
    window.removeEventListener('keydown', onWindowKeydown, true);
    if (rafId) cancelAnimationFrame(rafId);
    stopGuideSynth();
    void stopMic();
  });
</script>

<div class="ks-panel" role="region" aria-label={t('K歌实时音准评分')}>
  <div class="ks-top">
    <div class="ks-left-hud">
      <div class="ks-score-box">
        <span class="ks-score-num">{scoreTotal.toFixed(1)}</span>
        <span class="ks-score-sub">{t('实时得分')}</span>
      </div>
      {#if combo >= 3}
        <div class="ks-combo">{combo} COMBO</div>
      {/if}
      {#if lastBadge}
        <span class="ks-badge" class:perf={lastBadge === 'PERFECT'} class:good={lastBadge === 'GREAT' || lastBadge === 'GOOD'} class:miss={lastBadge === 'MISS'}>
          {lastBadge}
        </span>
      {/if}
      {#if vibratoActive}
        <span class="ks-badge vib">VIBRATO</span>
      {/if}
      {#if pitchTendency}
        <span class="ks-tendency" class:sharp={pitchTendency === 'sharp'} class:exact={pitchTendency === 'exact'} class:flat={pitchTendency === 'flat'}>
          {pitchTendency === 'sharp' ? t('偏高 ▲') : pitchTendency === 'flat' ? t('偏低 ▼') : t('精准 ●')}
        </span>
      {/if}
      <span class="ks-note">{t('当前音高')} <strong>{liveNoteName}</strong></span>
    </div>

    <div class="ks-controls">
      <button
        type="button"
        class="ks-btn"
        class:active={micActive}
        onclick={() => (micActive ? void stopMic() : void startMic())}
      >
        {#if micActive}<Mic size={14} /><span>{t('关闭麦克风')}</span>{:else}<MicOff size={14} /><span>{t('开启麦克风评分')}</span>{/if}
      </button>

      <div class="ks-denoise" role="group" aria-label={t('麦克风降噪')}>
        <ShieldCheck size={14} />
        <span>{t('降噪')}:</span>
        {#each [
          { id: 'off', label: t('关') },
          { id: 'standard', label: t('标准') },
          { id: 'strong', label: t('强力') },
        ] as d (d.id)}
          <button
            type="button"
            class="ks-mini"
            class:active={denoise === d.id}
            onclick={() => void setDenoiseMode(d.id as DenoiseLevel)}
          >{d.label}</button>
        {/each}
      </div>

      {#if micActive}
        <button type="button" class="ks-mini" disabled={calibratingNoise} onclick={calibrateNoiseFloor} title={t('保持安静 1 秒以学习当前房间底噪')}>
          {calibratingNoise ? t('校准中…') : t('校准底噪')}
        </button>
      {/if}

      <label class="ks-check" title={t('允许男女声相差一个八度（±12半音）同样算命中')}>
        <input type="checkbox" bind:checked={octaveForgive} />
        <span>{t('八度容错')}</span>
      </label>

      <label class="ks-lat" title={t('蓝牙耳机或麦克风采集延迟补偿')}>
        <SlidersHorizontal size={12} />
        <span>{latencyMs >= 0 ? `+${latencyMs}` : latencyMs}ms</span>
        <input type="range" min="-200" max="200" step="10" bind:value={latencyMs} />
      </label>

      {#if micDevices.length > 1}
        <select
          class="ks-mic-sel"
          value={selectedMicId}
          onchange={e => { selectedMicId = e.currentTarget.value; if (micActive) void startMic(); }}
        >
          <option value="">{t('默认麦克风')}</option>
          {#each micDevices as dev (dev.deviceId)}
            <option value={dev.deviceId}>{dev.label}</option>
          {/each}
        </select>
      {/if}

      <button type="button" class="ks-mini" onclick={() => openSummaryFromCurrent()} disabled={scoredFrames === 0}>
        <Award size={13} /> {t('结算')}
      </button>
      {#if lastSummary}
        <button type="button" class="ks-mini" onclick={() => (showSummary = true)} title={t('查看上次演唱的五维评分报告')}>
          <Sparkles size={12} /> {t('上次评分')} ({lastSummary.finalScore.toFixed(1)})
        </button>
      {/if}
      <button type="button" class="ks-mini" onclick={resetScoring} title={t('重置分数')}>
        <RotateCcw size={13} />
      </button>
      <button type="button" class="ks-mini" onclick={onclose} aria-label={t('关闭')}>
        <X size={14} />
      </button>
    </div>
  </div>

  <!-- KAREOKIE Training Toolbar: Key Shift, Tempo, Guide Synth, Vocal Blend & A-B Loop -->
  <div class="ks-train-bar">
    <div class="ks-group" role="group" aria-label={t('升降调')}>
      <span class="ks-g-label">{t('升降调')}</span>
      <button type="button" class="ks-mini" disabled={localKeyShift <= -6} onclick={() => applyKeyShift(localKeyShift - 1)}>-</button>
      <button type="button" class="ks-mini" class:active={localKeyShift !== 0} onclick={() => applyKeyShift(0)} title={t('重置原调')}>
        {localKeyShift === 0 ? t('原调') : `${localKeyShift > 0 ? '+' : ''}${localKeyShift}`}
      </button>
      <button type="button" class="ks-mini" disabled={localKeyShift >= 6} onclick={() => applyKeyShift(localKeyShift + 1)}>+</button>
    </div>

    <div class="ks-group" role="group" aria-label={t('练唱倍速')}>
      <Gauge size={13} />
      {#each [0.8, 0.9, 1.0, 1.1] as sp (sp)}
        <button type="button" class="ks-mini" class:active={Math.abs(localTempo - sp) < 0.02} onclick={() => applyTempo(sp)}>
          {sp.toFixed(1)}x
        </button>
      {/each}
    </div>

    <button
      type="button"
      class="ks-mini"
      class:active={guideMelodyOn}
      onclick={() => (guideMelodyOn = !guideMelodyOn)}
      title={t('开启后合成器将轻柔播放当前参考音高，辅助找准旋律')}
    >
      <Music2 size={13} /> {t('导唱旋律音')}
    </button>

    {#if aiKaraokeActive && onvocalmix}
      <label class="ks-lat" title={t('调节原唱人声与伴奏的混合比例')}>
        <Volume2 size={12} />
        <span>{t('导唱混音')} {Math.round(vocalMix * 100)}%</span>
        <input
          type="range"
          min="0"
          max="1"
          step="0.05"
          value={vocalMix}
          onchange={e => onvocalmix(e.currentTarget.valueAsNumber)}
        />
      </label>
    {/if}

    <div class="ks-group" role="group" aria-label={t('A-B 循环练唱')}>
      <Repeat size={13} />
      <button type="button" class="ks-mini" class:active={loopA !== null} onclick={setLoopPointA}>
        {loopA !== null ? `A ${fmtSec(loopA)}` : t('设 A 点')}
      </button>
      <button type="button" class="ks-mini" class:active={loopB !== null} onclick={setLoopPointB}>
        {loopB !== null ? `B ${fmtSec(loopB)}` : t('设 B 点')}
      </button>
      {#if loopA !== null || loopB !== null}
        <button type="button" class="ks-mini" onclick={clearLoop}>{t('清除循环')}</button>
      {/if}
    </div>
  </div>

  {#if micActive}
    <div class="ks-meter-row">
      <span class="ks-meter-label">{noiseGated ? t('底噪已抑制') : t('正在收音')}</span>
      <div class="ks-meter-track">
        <div class="ks-meter-fill" class:gated={noiseGated} style:width={`${Math.round(micLevel * 100)}%`}></div>
        <div class="ks-meter-gate" style:left={`${Math.min(95, Math.round(noiseFloor * (denoise === 'strong' ? 2.4 : denoise === 'standard' ? 1.65 : 1.05) * 650))}%`}></div>
      </div>
    </div>
  {/if}

  {#if micError}
    <div class="ks-msg err">{micError}</div>
  {:else if loading}
    <div class="ks-msg"><Loader2 size={15} class="spin" /> {t('正在从原唱干声提取 MIDI 音高图…')}</div>
  {:else if loadError}
    <div class="ks-msg err">{loadError}</div>
  {/if}

  <div class="ks-canvas-wrap">
    <canvas bind:this={canvasEl} class="ks-canvas"></canvas>
    {#if !micActive && !loading && !loadError}
      <div class="ks-hint-overlay">
        <Sparkles size={14} />
        <span>{t('点击上方「开启麦克风评分」并佩戴耳机跟唱，系统将实时对比原唱音高条打分')}</span>
      </div>
    {/if}
  </div>

  {#if showSummary && lastSummary}
    {@const sum = lastSummary}
    {@const rk = sum.rank}
    {@const radarValues = [sum.axes.pitch, sum.axes.timing, sum.axes.stability, sum.axes.vibrato, sum.axes.expression]}
    {@const radarLabels = [t('音准'), t('节奏'), t('稳定度'), t('颤音'), t('表现力')]}
    <div class="ks-summary-backdrop" role="presentation" onclick={() => (showSummary = false)}>
      <div class="ks-summary-card" role="dialog" aria-modal="true" tabindex="-1" onclick={e => e.stopPropagation()} onkeydown={e => { if (e.key === 'Escape') showSummary = false; }}>
        <div class="ks-sum-head">
          <div class="ks-rank" style:color={rk.color}>{rk.grade}</div>
          <div class="ks-sum-meta">
            <h3>{sum.songTitle || t('演唱结算')}</h3>
            {#if sum.songArtist}<small class="ks-sum-artist">{sum.songArtist}</small>{/if}
            <div class="ks-final-score">{sum.finalScore.toFixed(1)} <span>/ 100</span></div>
            <p class="ks-rank-desc">{rk.desc}</p>
            <div class="ks-sum-tags">
              <span>{t('升降调')}: <b>{sum.keyShift === 0 ? t('原调') : `${sum.keyShift > 0 ? '+' : ''}${sum.keyShift}`}</b></span>
              <span>{sum.tempo.toFixed(1)}x</span>
              <span>{t('命中率')}: <b>{sum.hitRate}%</b></span>
              <span>{t('颤音')}: <b>{sum.vibratoCount}</b> · <b>{sum.vibratoSecs.toFixed(1)}s</b></span>
            </div>
          </div>
        </div>

        <!-- 5-Axis SVG Pentagon Radar Chart -->
        <div class="ks-radar-wrap" aria-label={t('五维评分雷达图')}>
          <svg viewBox="0 0 200 192" class="ks-radar-svg">
            {#each [25, 50, 75, 100] as lvl (lvl)}
              <polygon
                points={radarPolygonPoints([lvl, lvl, lvl, lvl, lvl])}
                fill="none"
                stroke="rgba(255,255,255,0.12)"
                stroke-width="1"
              />
            {/each}
            {#each [0, 1, 2, 3, 4] as idx (idx)}
              {@const pt = radarVertex(idx, 64)}
              <line x1="100" y1="96" x2={pt.x.toFixed(1)} y2={pt.y.toFixed(1)} stroke="rgba(255,255,255,0.12)" stroke-width="1" />
            {/each}
            <polygon
              points={radarPolygonPoints(radarValues)}
              fill="rgba(30, 215, 96, 0.24)"
              stroke="var(--accent, #1ed760)"
              stroke-width="2"
            />
            {#each radarValues as val, idx (idx)}
              {@const dot = radarVertex(idx, (Math.max(0, Math.min(100, val)) / 100) * 64)}
              {@const lbl = radarVertex(idx, 80)}
              <circle cx={dot.x.toFixed(1)} cy={dot.y.toFixed(1)} r="3.2" fill="var(--accent, #1ed760)" />
              <text
                x={lbl.x.toFixed(1)}
                y={(lbl.y + 3).toFixed(1)}
                text-anchor="middle"
                fill="rgba(255,255,255,0.88)"
                font-size="9.5"
                font-weight="600"
              >{radarLabels[idx]}</text>
            {/each}
          </svg>
        </div>

        <div class="ks-dims">
          {#each [
            { label: t('音准'), value: sum.axes.pitch },
            { label: t('节奏'), value: sum.axes.timing },
            { label: t('稳定度'), value: sum.axes.stability },
            { label: t('颤音'), value: sum.axes.vibrato },
            { label: t('表现力'), value: sum.axes.expression },
          ] as dim (dim.label)}
            <div class="ks-dim">
              <span>{dim.label}</span>
              <div class="ks-bar"><i style:width={`${dim.value}%`}></i></div>
              <strong>{dim.value.toFixed(1)}</strong>
            </div>
          {/each}
        </div>

        <div class="ks-counts">
          <span>Perfect <b>{sum.perfectCount}</b></span>
          <span>Great <b>{sum.greatCount}</b></span>
          <span>Good <b>{sum.goodCount}</b></span>
          <span>Miss <b>{sum.missCount}</b></span>
          <span>Max Combo <b>{sum.maxCombo}</b></span>
        </div>

        <div class="ks-sum-actions">
          {#if onrestart && sum.songId === songId}
            <button type="button" class="ks-btn active" onclick={() => { showSummary = false; summaryShownForSong = ''; resetScoring(); onrestart(); }}>
              <RotateCcw size={14} /> {t('重唱一遍')}
            </button>
          {/if}
          <button type="button" class="ks-btn" onclick={() => (showSummary = false)}>
            {t('继续')}
          </button>
        </div>
      </div>
    </div>
  {/if}
</div>

<style>
  .ks-panel {
    width: 100%;
    border-radius: 16px;
    background: rgba(12, 14, 22, 0.78);
    border: 1px solid rgba(255, 255, 255, 0.14);
    backdrop-filter: blur(18px);
    padding: 10px 14px 12px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    box-shadow: 0 14px 36px rgba(0, 0, 0, 0.45);
  }
  .ks-top {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
  }
  .ks-left-hud {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .ks-score-box {
    display: inline-flex;
    align-items: baseline;
    gap: 6px;
    background: rgba(255, 255, 255, 0.08);
    padding: 4px 10px;
    border-radius: 10px;
  }
  .ks-score-num {
    font-size: 20px;
    font-weight: 800;
    color: var(--accent, #1ed760);
    font-variant-numeric: tabular-nums;
  }
  .ks-score-sub { font-size: 11px; opacity: 0.7; }
  .ks-combo {
    font-size: 12px;
    font-weight: 800;
    color: #facc15;
    letter-spacing: 0.04em;
  }
  .ks-badge {
    font-size: 11px;
    font-weight: 800;
    padding: 3px 8px;
    border-radius: 999px;
    background: rgba(255, 255, 255, 0.12);
  }
  .ks-badge.perf { background: rgba(34, 197, 94, 0.25); color: #4ade80; }
  .ks-badge.good { background: rgba(250, 204, 21, 0.24); color: #fde047; }
  .ks-badge.miss { background: rgba(248, 113, 113, 0.24); color: #fca5a5; }
  .ks-badge.vib { background: rgba(192, 132, 252, 0.28); color: #f0abfc; letter-spacing: 0.04em; }
  .ks-tendency {
    font-size: 11px;
    font-weight: 700;
    padding: 2px 7px;
    border-radius: 999px;
    background: rgba(255, 255, 255, 0.08);
  }
  .ks-tendency.exact { color: #4ade80; background: rgba(34, 197, 94, 0.18); }
  .ks-tendency.sharp { color: #fbbf24; background: rgba(251, 191, 36, 0.18); }
  .ks-tendency.flat { color: #38bdf8; background: rgba(56, 189, 248, 0.18); }
  .ks-train-bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    padding-top: 2px;
    border-top: 1px solid rgba(255, 255, 255, 0.08);
  }
  .ks-group {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-size: 11.5px;
    background: rgba(255, 255, 255, 0.05);
    padding: 2px 7px;
    border-radius: 999px;
  }
  .ks-g-label { opacity: 0.78; margin-right: 2px; }
  .ks-sum-head {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 16px;
    text-align: left;
  }
  .ks-sum-meta { display: flex; flex-direction: column; gap: 3px; }
  .ks-sum-artist { font-size: 12px; opacity: 0.7; }
  .ks-sum-tags {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
    font-size: 11.5px;
    opacity: 0.85;
  }
  .ks-radar-wrap {
    display: grid;
    place-items: center;
    margin: -4px 0;
  }
  .ks-radar-svg {
    width: 196px;
    height: 184px;
    overflow: visible;
  }
  .ks-note { font-size: 12px; opacity: 0.8; }
  .ks-note strong { color: #38bdf8; }
  .ks-controls {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }
  .ks-btn {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 5px 11px;
    border-radius: 999px;
    border: 1px solid rgba(255, 255, 255, 0.18);
    background: rgba(255, 255, 255, 0.08);
    color: #fff;
    font-size: 12px;
    font-weight: 600;
    cursor: pointer;
  }
  .ks-btn.active {
    background: var(--accent, #1ed760);
    color: #06180c;
    border-color: transparent;
  }
  .ks-denoise {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-size: 11.5px;
    background: rgba(255, 255, 255, 0.06);
    padding: 3px 8px;
    border-radius: 999px;
  }
  .ks-mini {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 3px 8px;
    border-radius: 999px;
    border: 1px solid rgba(255, 255, 255, 0.14);
    background: rgba(255, 255, 255, 0.06);
    color: #fff;
    font-size: 11px;
    cursor: pointer;
  }
  .ks-mini.active {
    background: #38bdf8;
    color: #08131d;
    border-color: transparent;
    font-weight: 700;
  }
  .ks-mini:disabled { opacity: 0.4; cursor: not-allowed; }
  .ks-check {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-size: 11.5px;
    cursor: pointer;
  }
  .ks-lat {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-size: 11px;
    opacity: 0.82;
  }
  .ks-lat input { width: 62px; accent-color: var(--accent, #1ed760); }
  .ks-mic-sel {
    max-width: 150px;
    height: 26px;
    line-height: 1.25;
    background: rgba(255, 255, 255, 0.08);
    color: #fff;
    border: 1px solid rgba(255, 255, 255, 0.16);
    border-radius: 8px;
    padding: 2px 8px;
    font-size: 11.5px;
  }
  .ks-meter-row {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 11px;
  }
  .ks-meter-label { width: 68px; opacity: 0.72; }
  .ks-meter-track {
    position: relative;
    flex: 1;
    height: 5px;
    border-radius: 999px;
    background: rgba(255, 255, 255, 0.12);
    overflow: hidden;
  }
  .ks-meter-fill {
    height: 100%;
    background: #22c55e;
    transition: width 0.05s linear;
  }
  .ks-meter-fill.gated { background: rgba(148, 163, 184, 0.55); }
  .ks-meter-gate {
    position: absolute;
    top: 0;
    bottom: 0;
    width: 2px;
    background: #facc15;
  }
  .ks-msg {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 12px;
    opacity: 0.85;
  }
  .ks-msg.err { color: #fca5a5; }
  .ks-canvas-wrap {
    position: relative;
    width: 100%;
    height: 130px;
    border-radius: 12px;
    background: rgba(6, 8, 14, 0.65);
    overflow: hidden;
  }
  .ks-canvas {
    width: 100%;
    height: 100%;
    display: block;
  }
  .ks-hint-overlay {
    position: absolute;
    inset: auto 12px 10px 12px;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 12px;
    padding: 6px 12px;
    border-radius: 999px;
    background: rgba(15, 18, 28, 0.82);
    color: rgba(255, 255, 255, 0.86);
    pointer-events: none;
  }
  .ks-summary-backdrop {
    position: fixed;
    inset: 0;
    z-index: 1300;
    background: rgba(0, 0, 0, 0.72);
    backdrop-filter: blur(12px);
    display: grid;
    place-items: center;
    padding: 20px;
  }
  .ks-summary-card {
    width: min(440px, 92vw);
    border-radius: 22px;
    background: #141722;
    border: 1px solid rgba(255, 255, 255, 0.16);
    padding: 26px 24px;
    text-align: center;
    display: flex;
    flex-direction: column;
    gap: 12px;
    box-shadow: 0 24px 64px rgba(0, 0, 0, 0.6);
  }
  .ks-rank {
    font-size: 56px;
    font-weight: 900;
    line-height: 1;
    letter-spacing: 0.04em;
  }
  .ks-summary-card h3 { margin: 0; font-size: 17px; }
  .ks-final-score { font-size: 32px; font-weight: 800; }
  .ks-final-score span { font-size: 14px; opacity: 0.55; }
  .ks-rank-desc { margin: 0; font-size: 13px; opacity: 0.75; }
  .ks-dims { display: flex; flex-direction: column; gap: 8px; text-align: left; }
  .ks-dim {
    display: grid;
    grid-template-columns: 112px 1fr 42px;
    align-items: center;
    gap: 10px;
    font-size: 12px;
  }
  .ks-bar {
    height: 7px;
    border-radius: 999px;
    background: rgba(255, 255, 255, 0.1);
    overflow: hidden;
  }
  .ks-bar i {
    display: block;
    height: 100%;
    background: var(--accent, #1ed760);
    border-radius: 999px;
  }
  .ks-counts {
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    gap: 10px;
    font-size: 12px;
    opacity: 0.84;
  }
  .ks-sum-actions {
    display: flex;
    justify-content: center;
    gap: 10px;
    margin-top: 6px;
  }
</style>
