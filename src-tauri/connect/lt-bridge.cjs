'use strict';

const readline = require('node:readline');
const lt = require('./listen-together.cjs');

const emit = obj => process.stdout.write(JSON.stringify(obj) + '\n');

let ws = null;
let serverUrl = lt.DEFAULT_RELAY_URL;
let username = '';
let sessionToken = '';
let pendingAction = null;
let autoApprove = true;
let pingTimer = null;
let reconnectTimer = null;
let reconnectAttempts = 0;
let manualClose = false;
let lastServerActivityAt = 0;
let pingSeq = 0;
let clockOffsetMs = 0; // estimated serverMs - Date.now()
let pingSampleCount = 0;
const RECONNECT_DELAYS_MS = [1000, 2000, 3000, 5000, 7000, 10000, 12000, 15000, 15000, 15000];

let state = {
  connectionState: 'disconnected', // disconnected | connecting | connected | error
  role: 'none', // none | host | guest
  roomCode: '',
  inviteCode: '',
  serverUrl: lt.DEFAULT_RELAY_URL,
  userId: '',
  hostId: '',
  users: [],
  pendingJoins: [],
  pendingSuggestions: [],
  currentTrack: null,
  isPlaying: false,
  positionMs: 0,
  lastUpdateMs: 0,
  volume: 1,
  queue: [],
  revision: 0,
  autoApprove: true,
  waitingApproval: false,
  error: '',
  statusMessage: '',
};

function publishState() {
  emit({ type: 'state', state: { ...state, autoApprove } });
}

function sendProto(type, writer) {
  if (!ws || ws.readyState !== WebSocket.OPEN) return false;
  ws.send(lt.encodeEnvelope(type, writer ? writer.toBuffer() : Buffer.alloc(0)));
  return true;
}

function sendPing() {
  const w = new lt.ProtoWriter();
  w.int64(1, Date.now());
  w.int64(2, ++pingSeq);
  sendProto('ping', w);
}

function serverNow() {
  return Date.now() + clockOffsetMs;
}

function estimatePosition(pos, effectiveServerTime, playing) {
  if (!playing || !effectiveServerTime) return Math.max(0, Number(pos) || 0);
  const delta = Math.max(0, serverNow() - Number(effectiveServerTime));
  return Math.max(0, Number(pos) + delta);
}

function clearReconnectTimer() {
  if (reconnectTimer) { clearTimeout(reconnectTimer); reconnectTimer = null; }
}

function resetRoomState(keepError = '') {
  clearReconnectTimer();
  if (pingTimer) { clearInterval(pingTimer); pingTimer = null; }
  sessionToken = '';
  reconnectAttempts = 0;
  state = {
    ...state,
    connectionState: 'disconnected',
    role: 'none',
    roomCode: '',
    inviteCode: '',
    userId: '',
    hostId: '',
    users: [],
    pendingJoins: [],
    pendingSuggestions: [],
    currentTrack: null,
    isPlaying: false,
    positionMs: 0,
    lastUpdateMs: 0,
    queue: [],
    revision: 0,
    waitingApproval: false,
    error: keepError,
    statusMessage: keepError ? '' : state.statusMessage,
  };
  publishState();
}

function closeSocket() {
  if (pingTimer) { clearInterval(pingTimer); pingTimer = null; }
  if (ws) {
    try { ws.onopen = ws.onmessage = ws.onerror = ws.onclose = null; ws.close(); } catch {}
    ws = null;
  }
}

function scheduleReconnect(reason) {
  if (manualClose || !sessionToken || state.role === 'none') {
    resetRoomState(reason || '与共同收听服务器的连接已断开');
    return;
  }
  if (reconnectAttempts >= RECONNECT_DELAYS_MS.length) {
    resetRoomState(reason || '多次重连失败，已离开共同收听房间');
    return;
  }
  const delayMs = RECONNECT_DELAYS_MS[reconnectAttempts];
  reconnectAttempts += 1;
  state = {
    ...state,
    connectionState: 'connecting',
    error: '',
    statusMessage: `连接波动，正在自动重连 (${reconnectAttempts}/${RECONNECT_DELAYS_MS.length})…`,
  };
  publishState();
  clearReconnectTimer();
  reconnectTimer = setTimeout(() => {
    reconnectTimer = null;
    if (manualClose || !sessionToken) return;
    connectAndRun(serverUrl, { kind: 'reconnect', sessionToken });
  }, delayMs);
}

function handleServerMessage(buf) {
  let msg;
  try {
    msg = lt.decodeEnvelope(buf);
  } catch {
    return;
  }
  const { type, payload } = msg;
  const r = new lt.ProtoReader(payload);

  switch (type) {
    case 'pong': {
      let clientTime = 0; let serverRecv = 0; let serverSend = 0;
      r.readFields((f, wt, v) => {
        if (f === 1) clientTime = Number(BigInt.asIntN(64, v));
        else if (f === 2) serverRecv = Number(BigInt.asIntN(64, v));
        else if (f === 3) serverSend = Number(BigInt.asIntN(64, v));
      });
      if (clientTime > 0 && serverSend > 0) {
        const now = Date.now();
        const rtt = now - clientTime;
        if (rtt >= 0 && rtt < 10000) {
          const sample = Math.round(((serverRecv + serverSend) / 2) - (clientTime + rtt / 2));
          clockOffsetMs = pingSampleCount === 0 ? sample : Math.round(clockOffsetMs * 0.65 + sample * 0.35);
          pingSampleCount++;
        }
      }
      break;
    }
    case 'room_created': {
      let roomCode = ''; let userId = ''; let token = '';
      r.readFields((f, wt, v) => {
        if (f === 1) roomCode = v.toString('utf8');
        else if (f === 2) userId = v.toString('utf8');
        else if (f === 3) token = v.toString('utf8');
      });
      if (token) sessionToken = token;
      reconnectAttempts = 0;
      state = {
        ...state,
        connectionState: 'connected',
        role: 'host',
        roomCode,
        inviteCode: lt.encodeInvite(serverUrl, roomCode),
        serverUrl,
        userId,
        hostId: userId,
        users: [{ userId, username, isHost: true, isConnected: true }],
        pendingJoins: [],
        pendingSuggestions: [],
        waitingApproval: false,
        error: '',
        statusMessage: '房间已创建，复制邀请码发送给好友即可同步收听',
      };
      publishState();
      emit({ type: 'host-sync-needed' });
      break;
    }
    case 'join_request': {
      let uid = ''; let uname = '';
      r.readFields((f, wt, v) => {
        if (f === 1) uid = v.toString('utf8');
        else if (f === 2) uname = v.toString('utf8');
      });
      if (autoApprove && state.role === 'host') {
        const w = new lt.ProtoWriter();
        w.string(1, uid);
        sendProto('approve_join', w);
      } else {
        state.pendingJoins = [...state.pendingJoins.filter(u => u.userId !== uid), { userId: uid, username: uname }];
        publishState();
      }
      break;
    }
    case 'join_approved': {
      let roomCode = ''; let userId = ''; let token = ''; let roomState = null;
      r.readFields((f, wt, v) => {
        if (f === 1) roomCode = v.toString('utf8');
        else if (f === 2) userId = v.toString('utf8');
        else if (f === 3) token = v.toString('utf8');
        else if (f === 4) roomState = lt.decodeRoomState(v);
      });
      if (token) sessionToken = token;
      reconnectAttempts = 0;
      state = {
        ...state,
        connectionState: 'connected',
        role: 'guest',
        roomCode,
        inviteCode: lt.encodeInvite(serverUrl, roomCode),
        serverUrl,
        userId,
        hostId: roomState ? roomState.hostId : '',
        users: roomState ? roomState.users : [],
        currentTrack: roomState ? roomState.currentTrack : null,
        isPlaying: roomState ? roomState.isPlaying : false,
        positionMs: roomState ? estimatePosition(roomState.position, roomState.lastUpdate, roomState.isPlaying) : 0,
        lastUpdateMs: Date.now(),
        volume: roomState ? roomState.volume : 1,
        queue: roomState ? roomState.queue : [],
        revision: roomState ? roomState.revision : 0,
        waitingApproval: false,
        error: '',
        statusMessage: '已加入共同收听房间',
      };
      publishState();
      if (roomState) {
        emit({
          type: 'apply-sync',
          sync: {
            kind: 'state',
            currentTrack: roomState.currentTrack,
            isPlaying: roomState.isPlaying,
            positionMs: state.positionMs,
            volume: roomState.volume,
            queue: roomState.queue,
          },
        });
      }
      break;
    }
    case 'reconnected': {
      let roomCode = ''; let userId = ''; let roomState = null; let isHost = false;
      r.readFields((f, wt, v) => {
        if (f === 1) roomCode = v.toString('utf8');
        else if (f === 2) userId = v.toString('utf8');
        else if (f === 3) roomState = lt.decodeRoomState(v);
        else if (f === 4) isHost = v !== 0n;
      });
      reconnectAttempts = 0;
      const nextRole = isHost || (roomState && roomState.hostId === userId) ? 'host' : 'guest';
      const nextPos = roomState ? estimatePosition(roomState.position, roomState.lastUpdate, roomState.isPlaying) : state.positionMs;
      state = {
        ...state,
        connectionState: 'connected',
        role: nextRole,
        roomCode: roomCode || state.roomCode,
        inviteCode: lt.encodeInvite(serverUrl, roomCode || state.roomCode),
        serverUrl,
        userId: userId || state.userId,
        hostId: roomState ? roomState.hostId : state.hostId,
        users: roomState ? roomState.users : state.users,
        currentTrack: roomState ? roomState.currentTrack : state.currentTrack,
        isPlaying: roomState ? roomState.isPlaying : state.isPlaying,
        positionMs: nextPos,
        lastUpdateMs: Date.now(),
        volume: roomState ? roomState.volume : state.volume,
        queue: roomState ? roomState.queue : state.queue,
        revision: roomState ? roomState.revision : state.revision,
        waitingApproval: false,
        error: '',
        statusMessage: '网络恢复，已自动重连回房间',
      };
      publishState();
      if (nextRole === 'host') {
        emit({ type: 'host-sync-needed' });
      } else if (roomState && roomState.currentTrack) {
        emit({
          type: 'apply-sync',
          sync: {
            kind: 'state',
            currentTrack: roomState.currentTrack,
            isPlaying: roomState.isPlaying,
            positionMs: nextPos,
            volume: roomState.volume,
            queue: roomState.queue,
          },
        });
      }
      break;
    }
    case 'join_rejected': {
      let reason = '';
      r.readFields((f, wt, v) => { if (f === 1) reason = v.toString('utf8'); });
      manualClose = true;
      closeSocket();
      resetRoomState(reason || '主持人拒绝了您的加入申请');
      break;
    }
    case 'user_joined': {
      let uid = ''; let uname = '';
      r.readFields((f, wt, v) => {
        if (f === 1) uid = v.toString('utf8');
        else if (f === 2) uname = v.toString('utf8');
      });
      state.pendingJoins = state.pendingJoins.filter(u => u.userId !== uid);
      if (!state.users.some(u => u.userId === uid)) {
        state.users = [...state.users, { userId: uid, username: uname, isHost: uid === state.hostId, isConnected: true }];
      }
      publishState();
      if (state.role === 'host') emit({ type: 'host-sync-needed' });
      break;
    }
    case 'user_left': {
      let uid = '';
      r.readFields((f, wt, v) => { if (f === 1) uid = v.toString('utf8'); });
      state.users = state.users.filter(u => u.userId !== uid);
      state.pendingJoins = state.pendingJoins.filter(u => u.userId !== uid);
      publishState();
      break;
    }
    case 'user_reconnected':
    case 'user_disconnected': {
      let uid = '';
      r.readFields((f, wt, v) => { if (f === 1) uid = v.toString('utf8'); });
      const online = type === 'user_reconnected';
      state.users = state.users.map(u => (u.userId === uid ? { ...u, isConnected: online } : u));
      publishState();
      break;
    }
    case 'host_changed': {
      let newHostId = '';
      r.readFields((f, wt, v) => { if (f === 1) newHostId = v.toString('utf8'); });
      state.hostId = newHostId;
      state.role = newHostId === state.userId ? 'host' : 'guest';
      state.users = state.users.map(u => ({ ...u, isHost: u.userId === newHostId }));
      state.statusMessage = state.role === 'host' ? '您已成为房间主持人' : '房间主持人已变更';
      publishState();
      break;
    }
    case 'kicked': {
      let reason = '';
      r.readFields((f, wt, v) => { if (f === 1) reason = v.toString('utf8'); });
      manualClose = true;
      closeSocket();
      resetRoomState(reason || '您已被主持人移出房间');
      break;
    }
    case 'error': {
      let code = ''; let message = '';
      r.readFields((f, wt, v) => {
        if (f === 1) code = v.toString('utf8');
        else if (f === 2) message = v.toString('utf8');
      });
      const fatalSession = /INVALID_SESSION|SESSION_EXPIRED|ROOM_NOT_FOUND/i.test(code) || /session|expired|not found/i.test(message);
      if (fatalSession && reconnectAttempts > 0) {
        manualClose = true;
        closeSocket();
        resetRoomState(message || '原共同收听房间已过期或已关闭，请重新创建或加入');
        break;
      }
      state.error = message || '共同收听同步发生错误';
      state.waitingApproval = false;
      publishState();
      break;
    }
    case 'sync_playback': {
      const act = {
        action: '',
        trackId: '',
        position: 0,
        trackInfo: null,
        queue: [],
        volume: state.volume,
        serverTime: 0,
        revision: 0,
        capturedAt: 0,
      };
      r.readFields((f, wt, v) => {
        if (f === 1) act.action = v.toString('utf8');
        else if (f === 2) act.trackId = v.toString('utf8');
        else if (f === 3) act.position = Number(BigInt.asIntN(64, v));
        else if (f === 4) act.trackInfo = lt.decodeTrackInfo(v);
        else if (f === 6) act.queue.push(lt.decodeTrackInfo(v));
        else if (f === 8) act.volume = wt === 5 ? v : state.volume;
        else if (f === 9) act.serverTime = Number(BigInt.asIntN(64, v));
        else if (f === 10) act.revision = Number(v);
        else if (f === 11) act.capturedAt = Number(BigInt.asIntN(64, v));
      });
      if (act.revision > 0 && act.revision < state.revision) break;
      if (act.revision > 0) state.revision = act.revision;
      if (act.trackInfo && act.trackInfo.id) state.currentTrack = act.trackInfo;
      if (act.queue.length) state.queue = act.queue;
      const effectiveAt = act.capturedAt || act.serverTime;
      const nextPlaying =
        act.action === 'pause' ? false :
        act.action === 'play' || act.action === 'change_track' || act.action === 'skip_next' || act.action === 'skip_prev' ? true :
        state.isPlaying;
      const posMs = estimatePosition(act.position, effectiveAt, nextPlaying);
      state.isPlaying = nextPlaying;
      state.positionMs = posMs;
      state.lastUpdateMs = Date.now();
      if (act.action === 'set_volume') state.volume = act.volume;
      publishState();
      if (state.role === 'guest') {
        const effectiveId = act.trackId || (act.trackInfo ? act.trackInfo.id : '');
        const effectiveInfo = act.trackInfo || (state.currentTrack && state.currentTrack.id === effectiveId ? state.currentTrack : null);
        emit({
          type: 'apply-sync',
          sync: {
            kind: 'action',
            action: act.action,
            trackId: effectiveId,
            trackInfo: effectiveInfo,
            isPlaying: state.isPlaying,
            positionMs: posMs,
            volume: state.volume,
            queue: act.queue,
          },
        });
      }
      break;
    }
    case 'sync_state': {
      let currentTrack = null; let isPlaying = false; let position = 0; let lastUpdate = 0;
      const queue = []; let volume = state.volume; let revision = 0;
      r.readFields((f, wt, v) => {
        if (f === 1) currentTrack = lt.decodeTrackInfo(v);
        else if (f === 2) isPlaying = v !== 0n;
        else if (f === 3) position = Number(BigInt.asIntN(64, v));
        else if (f === 4) lastUpdate = Number(BigInt.asIntN(64, v));
        else if (f === 5) queue.push(lt.decodeTrackInfo(v));
        else if (f === 6) volume = wt === 5 ? v : state.volume;
        else if (f === 7) revision = Number(v);
      });
      if (revision > 0 && revision < state.revision) break;
      if (revision > 0) state.revision = revision;
      if (currentTrack && currentTrack.id) state.currentTrack = currentTrack;
      if (queue.length) state.queue = queue;
      const posMs = estimatePosition(position, lastUpdate, isPlaying);
      state.isPlaying = isPlaying;
      state.positionMs = posMs;
      state.lastUpdateMs = Date.now();
      state.volume = volume;
      publishState();
      if (state.role === 'guest') {
        emit({
          type: 'apply-sync',
          sync: {
            kind: 'state',
            currentTrack,
            isPlaying,
            positionMs: posMs,
            volume,
            queue,
          },
        });
      }
      break;
    }
    case 'buffer_wait': {
      let trackId = '';
      r.readFields((f, wt, v) => { if (f === 1) trackId = v.toString('utf8'); });
      if (trackId && state.role === 'guest') {
        const w = new lt.ProtoWriter();
        w.string(1, trackId);
        sendProto('buffer_ready', w);
      }
      break;
    }
    case 'suggestion_received': {
      const sug = { suggestionId: '', fromUserId: '', fromUsername: '', trackInfo: null };
      r.readFields((f, wt, v) => {
        if (f === 1) sug.suggestionId = v.toString('utf8');
        else if (f === 2) sug.fromUserId = v.toString('utf8');
        else if (f === 3) sug.fromUsername = v.toString('utf8');
        else if (f === 4) sug.trackInfo = lt.decodeTrackInfo(v);
      });
      if (sug.suggestionId && sug.trackInfo) {
        state.pendingSuggestions = [...state.pendingSuggestions.filter(s => s.suggestionId !== sug.suggestionId), sug];
        publishState();
      }
      break;
    }
    case 'suggestion_approved': {
      let sid = '';
      r.readFields((f, wt, v) => { if (f === 1) sid = v.toString('utf8'); });
      state.pendingSuggestions = state.pendingSuggestions.filter(s => s.suggestionId !== sid);
      publishState();
      break;
    }
    default:
      break;
  }
}

function connectAndRun(targetUrl, action) {
  const isReconnect = action.kind === 'reconnect';
  clearReconnectTimer();
  closeSocket();
  manualClose = false;
  if (!isReconnect) {
    sessionToken = '';
    reconnectAttempts = 0;
  }
  serverUrl = lt.normalizeRelayUrl(targetUrl);
  pendingAction = action;
  clockOffsetMs = 0;
  pingSampleCount = 0;
  lastServerActivityAt = Date.now();
  state = {
    ...state,
    connectionState: 'connecting',
    serverUrl,
    error: '',
    waitingApproval: action.kind === 'join',
    statusMessage: isReconnect
      ? `连接波动，正在自动重连 (${Math.max(1, reconnectAttempts)}/${RECONNECT_DELAYS_MS.length})…`
      : action.kind === 'create'
        ? '正在创建共同收听房间…'
        : '正在连接并等待加入房间…',
  };
  publishState();

  const socket = new WebSocket(serverUrl);
  socket.binaryType = 'arraybuffer';
  ws = socket;

  socket.onopen = () => {
    if (ws !== socket) return;
    lastServerActivityAt = Date.now();
    state.connectionState = 'connected';
    publishState();
    sendPing();
    pingTimer = setInterval(() => {
      if (ws !== socket) return;
      if (Date.now() - lastServerActivityAt > 45000) {
        try { socket.close(); } catch {}
        return;
      }
      sendPing();
    }, 15000);
    if (pendingAction) {
      const act = pendingAction;
      pendingAction = null;
      if (act.kind === 'create') {
        const w = new lt.ProtoWriter();
        w.string(1, act.username);
        sendProto('create_room', w);
      } else if (act.kind === 'join') {
        const w = new lt.ProtoWriter();
        w.string(1, act.roomCode);
        w.string(2, act.username);
        sendProto('join_room', w);
      } else if (act.kind === 'reconnect') {
        const w = new lt.ProtoWriter();
        w.string(1, act.sessionToken);
        sendProto('reconnect', w);
      }
    }
  };

  socket.onmessage = ev => {
    if (ws !== socket) return;
    lastServerActivityAt = Date.now();
    if (ev.data instanceof ArrayBuffer) {
      handleServerMessage(Buffer.from(ev.data));
    } else if (Buffer.isBuffer(ev.data)) {
      handleServerMessage(ev.data);
    }
  };

  socket.onerror = () => {
    if (ws !== socket) return;
    if (!sessionToken || state.role === 'none') {
      state.error = '无法连接到同步服务器，请检查网络或邀请码';
      state.waitingApproval = false;
      state.connectionState = 'error';
      publishState();
    }
  };

  socket.onclose = () => {
    if (ws !== socket) return;
    if (pingTimer) { clearInterval(pingTimer); pingTimer = null; }
    ws = null;
    if (!manualClose && sessionToken && state.role !== 'none') {
      scheduleReconnect(state.error);
    } else if (state.role !== 'none' || state.waitingApproval) {
      resetRoomState(state.error || '与共同收听服务器的连接已断开');
    } else {
      state.connectionState = 'disconnected';
      publishState();
    }
  };
}

function handleCommand(cmd) {
  const { op } = cmd;
  try {
    switch (op) {
      case 'create_room': {
        const name = String(cmd.username || '').trim().slice(0, 32);
        if (!name) throw Error('请输入显示名称');
        username = name;
        const targetServer = cmd.serverUrl ? lt.normalizeRelayUrl(cmd.serverUrl) : lt.DEFAULT_RELAY_URL;
        connectAndRun(targetServer, { kind: 'create', username: name });
        break;
      }
      case 'join_room': {
        const name = String(cmd.username || '').trim().slice(0, 32);
        if (!name) throw Error('请输入显示名称');
        const decoded = lt.decodeInvite(cmd.inviteCode);
        username = name;
        connectAndRun(decoded.serverUrl, { kind: 'join', roomCode: decoded.roomCode, username: name });
        break;
      }
      case 'leave_room': {
        manualClose = true;
        sendProto('leave_room', null);
        closeSocket();
        resetRoomState('');
        break;
      }
      case 'approve_join': {
        const w = new lt.ProtoWriter();
        w.string(1, String(cmd.userId || ''));
        sendProto('approve_join', w);
        state.pendingJoins = state.pendingJoins.filter(u => u.userId !== cmd.userId);
        publishState();
        break;
      }
      case 'reject_join': {
        const w = new lt.ProtoWriter();
        w.string(1, String(cmd.userId || ''));
        w.string(2, String(cmd.reason || '主持人未批准加入'));
        sendProto('reject_join', w);
        state.pendingJoins = state.pendingJoins.filter(u => u.userId !== cmd.userId);
        publishState();
        break;
      }
      case 'kick_user': {
        const w = new lt.ProtoWriter();
        w.string(1, String(cmd.userId || ''));
        w.string(2, '已被主持人移出房间');
        sendProto('kick_user', w);
        break;
      }
      case 'transfer_host': {
        const w = new lt.ProtoWriter();
        w.string(1, String(cmd.newHostId || ''));
        sendProto('transfer_host', w);
        break;
      }
      case 'playback_action': {
        if (state.role !== 'host') break;
        const w = new lt.ProtoWriter();
        w.string(1, cmd.action);
        if (cmd.trackId) w.string(2, cmd.trackId);
        if (cmd.position !== undefined && cmd.position !== null) w.int64(3, cmd.position);
        if (cmd.trackInfo) w.message(4, lt.encodeTrackInfo(cmd.trackInfo));
        if (Array.isArray(cmd.queue)) {
          for (const item of cmd.queue.slice(0, 50)) {
            w.message(6, lt.encodeTrackInfo(item));
          }
        }
        if (cmd.volume !== undefined && cmd.volume !== null) w.float(8, cmd.volume);
        if (['play', 'pause', 'seek', 'change_track'].includes(cmd.action)) {
          w.int64(11, serverNow());
        }
        sendProto('playback_action', w);
        if (cmd.trackInfo) state.currentTrack = cmd.trackInfo;
        if (cmd.action === 'play' || cmd.action === 'change_track') state.isPlaying = true;
        else if (cmd.action === 'pause') state.isPlaying = false;
        if (cmd.position !== undefined) state.positionMs = Number(cmd.position) || 0;
        if (cmd.volume !== undefined) state.volume = Number(cmd.volume) || 1;
        state.lastUpdateMs = Date.now();
        break;
      }
      case 'buffer_ready': {
        if (cmd.trackId) {
          const w = new lt.ProtoWriter();
          w.string(1, cmd.trackId);
          sendProto('buffer_ready', w);
        }
        break;
      }
      case 'suggest_track': {
        if (state.role !== 'guest' || !cmd.trackInfo) break;
        const w = new lt.ProtoWriter();
        w.message(1, lt.encodeTrackInfo(cmd.trackInfo));
        sendProto('suggest_track', w);
        state.statusMessage = '已向主持人推荐该歌曲';
        publishState();
        break;
      }
      case 'approve_suggestion': {
        if (state.role !== 'host') break;
        const w = new lt.ProtoWriter();
        w.string(1, String(cmd.suggestionId || ''));
        sendProto('approve_suggestion', w);
        state.pendingSuggestions = state.pendingSuggestions.filter(s => s.suggestionId !== cmd.suggestionId);
        publishState();
        break;
      }
      case 'reject_suggestion': {
        if (state.role !== 'host') break;
        const w = new lt.ProtoWriter();
        w.string(1, String(cmd.suggestionId || ''));
        w.string(2, '主持人已忽略推荐');
        sendProto('reject_suggestion', w);
        state.pendingSuggestions = state.pendingSuggestions.filter(s => s.suggestionId !== cmd.suggestionId);
        publishState();
        break;
      }
      case 'request_sync': {
        sendProto('request_sync', null);
        break;
      }
      case 'set_auto_approve': {
        autoApprove = Boolean(cmd.enabled);
        state.autoApprove = autoApprove;
        publishState();
        break;
      }
      case 'status': {
        publishState();
        break;
      }
      default:
        break;
    }
  } catch (err) {
    state.error = err && err.message ? err.message : String(err);
    publishState();
  }
}

const input = readline.createInterface({ input: process.stdin });
input.on('line', line => {
  try {
    handleCommand(JSON.parse(line));
  } catch {}
});
input.once('close', () => {
  closeSocket();
  process.exit(0);
});
emit({ type: 'ready' });
publishState();
