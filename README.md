# YTM Desk Next (Windows)

<p align="center">
  <strong>Native Windows Desktop Client for YouTube Music</strong><br/>
  Built with Tauri 2, Rust, Svelte 5, and libmpv
</p>

<p align="center">
  <a href="#english">English</a> · <a href="#简体中文">简体中文</a> ·
  <a href="https://github.com/zuucha-gg/ytm-desk-next/releases">Downloads</a> ·
  <a href="https://github.com/zuucha-gg/ytm-desk-android">Android Companion App</a>
</p>

---

<a id="english"></a>

## English

**YTM Desk Next** is a lightweight, native Windows desktop client for YouTube Music powered by Tauri 2, Rust, Svelte 5, and a dedicated libmpv/WASAPI audio engine. It is designed for responsive playback, rich word/syllable-timed lyrics, real-time audio visualization, AI karaoke, and seamless LAN pairing with the [Android app](https://github.com/zuucha-gg/ytm-desk-android).

### Key Features

- **Native Audio Engine (`libmpv` & WASAPI)**
  - Output device selector, **WASAPI Exclusive Mode**, loudness normalization, silence trim, configurable crossfade, parametric EQ, speed/pitch shift, and stereo reverb.
  - **SponsorBlock** auto-skip for non-music segments in music videos.
- **Immersive Theater Mode (`F11`) & Real-Time Audio Spectrum**
  - WASAPI loopback 1024-pt FFT **48-band real-time audio spectrum** (Bars / Wave / Ring).
  - Rotating vinyl / album cover switch, dynamic blurred backdrop, smooth track-switch animations, and floating desktop lyrics / mini widget.
- **Multi-Source Word-Synced Lyrics**
  - Concurrent providers (Better Lyrics, LRCLIB, NetEase, YouTube captions) with word/syllable-level sweep, romanization, translation, per-track timing offset calibration, and shareable **Lyric Posters**.
- **AI Karaoke & Live Pitch Scoring**
  - Vocal separation with **0–100% guide vocal mix**, Rust FFT-MPM vocal pitch graph extraction, and 3-layer denoised microphone pitch scoring.
- **Queue, Playlists & Offline Library**
  - True visible queue shuffling (immediately shuffles the upcoming queue list and restores original order when toggled off), duplicate prevention, and smart offline downloads with embedded `.lrc` lyrics.
  - **External Playlist Importer** (Spotify / NetEase / QQ Music / Apple Music) and **Playlist Doctor** (duplicate & unavailable track cleanup).
- **PC ↔ Android LAN Hub**
  - Local network handoff, wireless headphone audio streaming to Android, PC GPU AI Karaoke offload for Android, and automatic cross-device preference/offset sync.
- **Multi-Language UI & In-App Updater**
  - Supports Simplified Chinese, Traditional Chinese, English, Japanese, Korean, and Malay, plus one-click GitHub Releases updates.

### Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Space` | Play / Pause |
| `←` / `→` | Seek −5s / +5s |
| `Ctrl + ←` / `Ctrl + →` | Previous / Next track |
| `F11` | Toggle Fullscreen Theater Mode |
| `Ctrl + K` | Focus Search |

### Installation

Download the latest Windows installer (`YTM Desk Next_*_x64-setup.exe`) from the [Releases](https://github.com/zuucha-gg/ytm-desk-next/releases) page.

### Building from Source

**Prerequisites**: Windows 10/11 x64, Node.js 20+, Rust stable toolchain, WebView2, and MSVC Build Tools.

```powershell
# 1. Install frontend dependencies
npm install

# 2. Place runtime helpers (libmpv-2.dll, yt-dlp.exe, YtmMpv.exe, etc.) into src-tauri/tools/
#    (Run platform/windows/Build-AudioHost.ps1 to compile native C++ audio/media hosts)

# 3. Run in development mode
npm run tauri dev

# 4. Build Windows NSIS installer
npx tauri build --bundles nsis
```

---

<a id="简体中文"></a>

## 简体中文

**YTM Desk Next** 是一款基于 Tauri 2、Rust、Svelte 5 与 libmpv/WASAPI 打造的轻量级 Windows 原生 YouTube Music 桌面客户端，主打流畅播控、多源逐字歌词、实时音频频谱、AI 伴奏打分以及与 [安卓客户端](https://github.com/zuucha-gg/ytm-desk-android) 的局域网无缝联动。

### 核心特性

- **原生音频引擎（`libmpv` & WASAPI）**
  - 支持音频输出设备切换、**WASAPI 独占模式**、响度均衡、首尾静音裁剪、交叉淡入淡出、均衡器、变速/变调与立体声混响。
  - 内置 **SponsorBlock**，自动跳过 MV 中的非音乐片段。
- **全屏剧院模式（`F11`）与实时音频频谱**
  - 基于 WASAPI 环回采集的 1024 点 FFT **48 频段实时频谱**（柱状 / 波形 / 环形）。
  - 黑胶唱片 / 专辑封面切换、流光动态背景、丝滑切歌动画、桌面悬浮歌词与轻量悬浮窗。
- **多源逐字歌词与歌词海报**
  - 并发聚合 Better Lyrics、LRCLIB、网易云与 YouTube 字幕，支持逐字/音节推进、罗马音与翻译双语显示、单曲时间轴微调，以及一键生成**歌词海报**。
- **AI 卡拉 OK 伴奏与实时音准打分**
  - 支持 **0–100% 导唱比例调节**、Rust FFT-MPM 干声参考音高提取，以及三层麦克风降噪的实时练歌打分。
- **队列管理、歌单工具与离线下载**
  - **可见式随机播放**（开启后直接打乱并展示在待播队列中，关闭后恢复原序）、一键防重、带 `.lrc` 歌词的离线下载管理。
  - 内置**外部歌单导入器**（Spotify / 网易云 / QQ 音乐 / Apple Music）与**歌单体检工具**（去重与灰歌清理）。
- **PC ↔ 安卓局域网互联（LAN Hub）**
  - 局域网无缝接力播放、手机无线耳机听电脑音频、手机调用 PC 独显跑 AI 伴奏、双端置顶/屏蔽艺人/歌词时间轴自动双向同步。
- **多语言界面与应用内更新**
  - 完整支持简体中文、繁體中文、English、日本語、한국어、Bahasa Melayu，支持从 GitHub Releases 一键检查更新。

### 常用快捷键

| 快捷键 | 功能 |
| :--- | :--- |
| `Space` | 播放 / 暂停 |
| `←` / `→` | 倒退 5 秒 / 快进 5 秒 |
| `Ctrl + ←` / `Ctrl + →` | 上一首 / 下一首 |
| `F11` | 进入 / 退出全屏剧院模式 |
| `Ctrl + K` | 打开搜索 |

### 下载安装

前往 [Releases](https://github.com/zuucha-gg/ytm-desk-next/releases) 页面下载最新 Windows 安装包（`YTM Desk Next_*_x64-setup.exe`）直接安装即可。

### 从源码构建

**环境要求**：Windows 10/11 x64、Node.js 20+、Rust Stable、WebView2、MSVC 构建工具。

```powershell
# 1. 安装前端依赖
npm install

# 2. 准备外部运行时（将 libmpv-2.dll、yt-dlp.exe 等放入 src-tauri/tools/，
#    并可通过 platform/windows/Build-AudioHost.ps1 编译原生 C++ 音频宿主）

# 3. 启动开发环境
npm run tauri dev

# 4. 构建 Windows NSIS 安装包
npx tauri build --bundles nsis
```

---

### Disclaimer / 免责声明

This is an unofficial, independent third-party client created for personal and educational use. It is not affiliated with, endorsed by, or sponsored by Google LLC or YouTube.

本项目为独立开发的非官方第三方客户端，仅供个人学习与技术交流使用，与 Google LLC 或 YouTube 没有任何隶属或合作关系。
