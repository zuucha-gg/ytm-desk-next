'use strict';

const zlib = require('node:zlib');

const DEFAULT_RELAY_URL = 'wss://metroserverx.meowery.eu/ws';

// Minimal Proto3 wire writer / reader tailored for listentogether.proto
class ProtoWriter {
  constructor() {
    this.parts = [];
  }
  _varint(n) {
    let v = BigInt.asUintN(64, BigInt(n));
    const bytes = [];
    while (v >= 0x80n) {
      bytes.push(Number((v & 0x7fn) | 0x80n));
      v >>= 7n;
    }
    bytes.push(Number(v));
    this.parts.push(Buffer.from(bytes));
  }
  _tag(field, wireType) {
    this._varint((BigInt(field) << 3n) | BigInt(wireType));
  }
  string(field, val) {
    if (val === undefined || val === null || val === '') return;
    const buf = Buffer.from(String(val), 'utf8');
    this._tag(field, 2);
    this._varint(buf.length);
    this.parts.push(buf);
  }
  bytes(field, buf) {
    if (!buf || !buf.length) return;
    this._tag(field, 2);
    this._varint(buf.length);
    this.parts.push(buf);
  }
  bool(field, val) {
    if (!val) return;
    this._tag(field, 0);
    this._varint(1);
  }
  int64(field, val) {
    if (val === undefined || val === null || Number(val) === 0) return;
    this._tag(field, 0);
    this._varint(BigInt(Math.trunc(Number(val))));
  }
  float(field, val) {
    if (val === undefined || val === null || Number(val) === 0) return;
    this._tag(field, 5);
    const buf = Buffer.allocUnsafe(4);
    buf.writeFloatLE(Number(val), 0);
    this.parts.push(buf);
  }
  message(field, buf) {
    if (!buf || !buf.length) return;
    this.bytes(field, buf);
  }
  toBuffer() {
    return Buffer.concat(this.parts);
  }
}

class ProtoReader {
  constructor(buf) {
    this.buf = Buffer.isBuffer(buf) ? buf : Buffer.from(buf);
    this.pos = 0;
  }
  _varint() {
    let res = 0n;
    let shift = 0n;
    while (this.pos < this.buf.length) {
      const b = BigInt(this.buf[this.pos++]);
      res |= (b & 0x7fn) << shift;
      if ((b & 0x80n) === 0n) return res;
      shift += 7n;
    }
    throw Error('Truncated varint');
  }
  _skip(wireType) {
    if (wireType === 0) this._varint();
    else if (wireType === 1) this.pos += 8;
    else if (wireType === 2) {
      const len = Number(this._varint());
      this.pos += len;
    } else if (wireType === 5) this.pos += 4;
    else throw Error(`Unsupported wireType ${wireType}`);
  }
  readFields(onField) {
    while (this.pos < this.buf.length) {
      const tag = Number(this._varint());
      const field = tag >>> 3;
      const wireType = tag & 7;
      if (wireType === 0) {
        onField(field, wireType, this._varint());
      } else if (wireType === 2) {
        const len = Number(this._varint());
        const slice = this.buf.subarray(this.pos, this.pos + len);
        this.pos += len;
        onField(field, wireType, slice);
      } else if (wireType === 5) {
        const val = this.buf.readFloatLE(this.pos);
        this.pos += 4;
        onField(field, wireType, val);
      } else {
        this._skip(wireType);
      }
    }
  }
}

const asInt = v => Number(BigInt.asIntN(64, v));

function encodeTrackInfo(track) {
  if (!track || !track.id) return Buffer.alloc(0);
  const w = new ProtoWriter();
  w.string(1, track.id);
  w.string(2, track.title || '');
  w.string(3, track.artist || '');
  w.string(4, track.album || '');
  w.int64(5, Math.max(0, Math.round(Number(track.duration) || 0)));
  w.string(6, track.thumbnail || '');
  w.string(7, track.suggestedBy || '');
  return w.toBuffer();
}

function decodeTrackInfo(buf) {
  const out = { id: '', title: '', artist: '', album: '', duration: 0, thumbnail: '', suggestedBy: '' };
  new ProtoReader(buf).readFields((f, wt, v) => {
    if (f === 1) out.id = v.toString('utf8');
    else if (f === 2) out.title = v.toString('utf8');
    else if (f === 3) out.artist = v.toString('utf8');
    else if (f === 4) out.album = v.toString('utf8');
    else if (f === 5) out.duration = asInt(v);
    else if (f === 6) out.thumbnail = v.toString('utf8');
    else if (f === 7) out.suggestedBy = v.toString('utf8');
  });
  return out;
}

function decodeUserInfo(buf) {
  const out = { userId: '', username: '', isHost: false, isConnected: true };
  new ProtoReader(buf).readFields((f, wt, v) => {
    if (f === 1) out.userId = v.toString('utf8');
    else if (f === 2) out.username = v.toString('utf8');
    else if (f === 3) out.isHost = v !== 0n;
    else if (f === 4) out.isConnected = v !== 0n;
  });
  return out;
}

function decodeRoomState(buf) {
  const out = {
    roomCode: '',
    hostId: '',
    users: [],
    currentTrack: null,
    isPlaying: false,
    position: 0,
    lastUpdate: 0,
    volume: 1,
    queue: [],
    revision: 0,
  };
  new ProtoReader(buf).readFields((f, wt, v) => {
    if (f === 1) out.roomCode = v.toString('utf8');
    else if (f === 2) out.hostId = v.toString('utf8');
    else if (f === 3) out.users.push(decodeUserInfo(v));
    else if (f === 4) out.currentTrack = decodeTrackInfo(v);
    else if (f === 5) out.isPlaying = v !== 0n;
    else if (f === 6) out.position = asInt(v);
    else if (f === 7) out.lastUpdate = asInt(v);
    else if (f === 8) out.volume = wt === 5 ? v : 1;
    else if (f === 9) out.queue.push(decodeTrackInfo(v));
    else if (f === 10) out.revision = Number(v);
  });
  return out;
}

function encodeEnvelope(type, payloadBuf) {
  const w = new ProtoWriter();
  w.string(1, type);
  if (payloadBuf && payloadBuf.length) w.bytes(2, payloadBuf);
  return w.toBuffer();
}

function decodeEnvelope(buf) {
  let type = '';
  let payload = Buffer.alloc(0);
  let compressed = false;
  new ProtoReader(buf).readFields((f, wt, v) => {
    if (f === 1) type = v.toString('utf8');
    else if (f === 2) payload = v;
    else if (f === 3) compressed = v !== 0n;
  });
  if (compressed && payload.length) {
    payload = zlib.gunzipSync(payload);
  }
  return { type, payload };
}

function encodeInvite(serverUrl, roomCode) {
  const s = normalizeRelayUrl(serverUrl || DEFAULT_RELAY_URL);
  const r = String(roomCode || '').trim().toUpperCase();
  if (!r) return '';
  if (s === DEFAULT_RELAY_URL) return r;
  const packed = Buffer.from(JSON.stringify({ v: 1, s, r }), 'utf8').toString('base64url');
  return `YTM1:${packed}`;
}

function decodeInvite(input) {
  const raw = String(input || '').trim();
  if (!raw) throw Error('请输入邀请码');
  if (raw.startsWith('YTM1:')) {
    let parsed;
    try {
      parsed = JSON.parse(Buffer.from(raw.slice(5), 'base64url').toString('utf8'));
    } catch {
      throw Error('邀请码格式无效');
    }
    const serverUrl = normalizeRelayUrl(parsed && parsed.s);
    const roomCode = String((parsed && parsed.r) || '').trim().toUpperCase();
    if (!/^[A-Z0-9_-]{4,24}$/.test(roomCode)) throw Error('邀请码内的房间代码无效');
    return { serverUrl, roomCode };
  }
  if (/^wss?:\/\//i.test(raw) || /^https?:\/\//i.test(raw)) {
    const u = new URL(raw);
    const room = String(u.searchParams.get('room') || '').trim().toUpperCase();
    if (!/^[A-Z0-9_-]{4,24}$/.test(room)) throw Error('链接中缺少有效的房间代码');
    u.searchParams.delete('room');
    const wsProto = u.protocol === 'https:' ? 'wss:' : u.protocol === 'http:' ? 'ws:' : u.protocol;
    const serverUrl = normalizeRelayUrl(`${wsProto}//${u.host}${u.pathname}`);
    return { serverUrl, roomCode: room };
  }
  const clean = raw.toUpperCase();
  if (/^[A-Z0-9_-]{4,24}$/.test(clean)) {
    return { serverUrl: DEFAULT_RELAY_URL, roomCode: clean };
  }
  throw Error('无法识别该邀请码，请确认完整复制');
}

function normalizeRelayUrl(url) {
  const raw = String(url || '').trim() || DEFAULT_RELAY_URL;
  const u = new URL(raw);
  if (u.protocol !== 'wss:' && u.protocol !== 'ws:') {
    throw Error('仅支持 ws:// 或 wss:// 同步服务器');
  }
  return u.toString();
}

module.exports = {
  DEFAULT_RELAY_URL,
  ProtoWriter,
  ProtoReader,
  encodeTrackInfo,
  decodeTrackInfo,
  decodeUserInfo,
  decodeRoomState,
  encodeEnvelope,
  decodeEnvelope,
  encodeInvite,
  decodeInvite,
  normalizeRelayUrl,
};
