'use strict';

const fs = require('node:fs');
const path = require('node:path');
const os = require('node:os');
const readline = require('node:readline');
const { randomBytes } = require('node:crypto');
const { startConnect } = require('./connect.cjs');
const { createPairing } = require('./connect-pairing.cjs');
const client = require('./connect-client.cjs');

const storePath = process.env.YTM_CONNECT_STORE || '';

function loadStore() {
  if (storePath) {
    try {
      const raw = JSON.parse(fs.readFileSync(storePath, 'utf8'));
      if (raw && typeof raw.id === 'string' && /^[0-9a-f]{32}$/.test(raw.id)) {
        return {
          id: raw.id,
          peers: Array.isArray(raw.peers) ? raw.peers : [],
          remoteBindings: raw.remoteBindings && typeof raw.remoteBindings === 'object' ? raw.remoteBindings : {},
        };
      }
    } catch {}
  }
  return { id: randomBytes(16).toString('hex'), peers: [], remoteBindings: {} };
}

const record = loadStore();

function saveStore() {
  if (!storePath) return;
  try {
    fs.mkdirSync(path.dirname(storePath), { recursive: true });
    fs.writeFileSync(storePath, JSON.stringify({
      id: record.id,
      peers: record.peers,
      remoteBindings: record.remoteBindings,
    }));
  } catch {}
}

saveStore();

const requests = new Map();
const send = message => process.stdout.write(JSON.stringify(message) + '\n');
let sequence = 0;

function ask(message) {
  return new Promise((resolve, reject) => {
    const request = ++sequence;
    const timeout = setTimeout(() => {
      requests.delete(request);
      reject(Error('Desktop response timed out'));
    }, message.type === 'confirm' ? 85000 :
      ['receive', 'play-track', 'queue-play', 'next', 'previous', 'queue-add', 'queue-add-next'].includes(message.action) ? 33500 : 4000);
    requests.set(request, response => {
      clearTimeout(timeout);
      if (response.error) reject(Error(response.error)); else resolve(response.value);
    });
    send({ ...message, request });
  });
}

const pairing = createPairing(
  record,
  updated => {
    record.peers = updated.peers;
    saveStore();
  },
  (code, name) => ask({ type: 'confirm', code, name }),
  success => send({ type: 'notice', message: success ? '设备已配对' : '配对未完成', names: pairing.names })
);

const action = (act, id, value, context) => ask({ type: 'command', action: act, id, value, context });

let remoteState = {
  connectedHost: null,
  binding: null,
  code: null,
  busy: false,
  error: null,
  warning: null,
  snapshot: null,
  queue: null,
};

function emitRemote() {
  send({
    type: 'remote-state',
    state: {
      connectedHost: remoteState.connectedHost,
      code: remoteState.code,
      busy: remoteState.busy,
      error: remoteState.error,
      warning: remoteState.warning,
      snapshot: remoteState.snapshot,
      queue: remoteState.queue,
      pairedIds: Object.keys(record.remoteBindings || {}),
    },
  });
}

async function handleRpc(rpc) {
  const { rpcId, method, params = {} } = rpc;
  const ok = result => send({ type: 'rpc-reply', rpcId, value: result });
  const fail = err => send({ type: 'rpc-reply', rpcId, error: String(err && err.message ? err.message : err) });

  try {
    switch (method) {
      case 'discover': {
        const hosts = await client.discover(record.id, Number(params.timeoutMs) || 1400);
        const enriched = hosts.map(h => ({
          ...h,
          paired: Boolean(record.remoteBindings && record.remoteBindings[h.id]),
        }));
        ok(enriched);
        break;
      }
      case 'pair-connect': {
        const host = params.host;
        if (!host || !host.id || !host.address) throw Error('设备信息无效');
        remoteState = {
          connectedHost: null,
          binding: null,
          code: null,
          busy: true,
          error: null,
          warning: null,
          snapshot: null,
          queue: null,
        };
        emitRemote();
        try {
          let binding = record.remoteBindings && record.remoteBindings[host.id];
          const runPair = async () => client.pair(host, os.hostname().slice(0, 48), code => {
            remoteState.code = code;
            emitRemote();
          });
          if (!binding) {
            if (!host.pairing) throw Error('请先在目标设备开启「允许其他设备控制 / 生成配对码」');
            binding = await runPair();
          }
          let snap;
          try {
            snap = await client.command(host, binding, 'status');
          } catch (err) {
            if (err && err.status === 401 && host.pairing) {
              binding = await runPair();
              snap = await client.command(host, binding, 'status');
            } else {
              throw err;
            }
          }
          record.remoteBindings[host.id] = binding;
          saveStore();
          let queue = null;
          try { queue = await client.command(host, binding, 'queue'); } catch {}
          remoteState = {
            connectedHost: host,
            binding,
            code: null,
            busy: false,
            error: null,
            warning: null,
            snapshot: snap,
            queue,
          };
          emitRemote();
          ok({ host, snapshot: snap, queue });
        } catch (err) {
          const message = err && err.status === 401
            ? '目标设备已取消配对，请重新生成配对码后连接'
            : String(err && err.message ? err.message : err);
          remoteState = {
            ...remoteState,
            connectedHost: null,
            binding: null,
            code: null,
            busy: false,
            error: message,
          };
          emitRemote();
          fail(message);
        }
        break;
      }
      case 'disconnect': {
        remoteState = {
          connectedHost: null,
          binding: null,
          code: null,
          busy: false,
          error: null,
          warning: null,
          snapshot: null,
          queue: null,
        };
        emitRemote();
        ok(true);
        break;
      }
      case 'command': {
        if (!remoteState.connectedHost || !remoteState.binding) throw Error('尚未连接到任何远程设备');
        const snap = await client.command(
          remoteState.connectedHost,
          remoteState.binding,
          params.action,
          params.id,
          params.value,
          params.context
        );
        if (params.action === 'queue') {
          remoteState.queue = snap;
        } else {
          remoteState.snapshot = snap;
          if (['play-track', 'queue-play', 'next', 'previous', 'queue-shuffle', 'queue-repeat', 'queue-add', 'queue-add-next', 'receive'].includes(params.action)) {
            try { remoteState.queue = await client.command(remoteState.connectedHost, remoteState.binding, 'queue'); } catch {}
          }
        }
        remoteState.warning = null;
        emitRemote();
        ok(snap);
        break;
      }
      default:
        throw Error('Unknown method');
    }
  } catch (err) {
    fail(err);
  }
}

async function main() {
  let server = null;
  let hostError = null;
  try {
    server = await startConnect(action, pairing);
  } catch (err) {
    hostError = err && err.message ? err.message : String(err);
  }

  const input = readline.createInterface({ input: process.stdin });
  input.on('line', line => {
    let response;
    try { response = JSON.parse(line); } catch { return; }
    if (response.open) {
      if (!server) {
        send({ type: 'notice', message: `本地被控服务未启动: ${hostError || '端口被占用'}` });
        return;
      }
      pairing.open();
      send({ type: 'notice', code: pairing.pin, message: '90 秒内可在手机端输入下方 6 位配对码连接此电脑', names: pairing.names });
      return;
    }
    if (response.rpcId) {
      void handleRpc(response);
      return;
    }
    const callback = requests.get(response.request);
    if (!callback) return;
    requests.delete(response.request);
    callback(response);
  });

  let pollingHost = false;
  let pollingRemote = false;
  let remotePollCounter = 0;

  const ticker = setInterval(async () => {
    if (server && !pollingHost && pairing.names.length) {
      pollingHost = true;
      try {
        const state = await action('status');
        server.publish(JSON.stringify([state.id, state.playing, state.volume, state.durationMs]));
      } catch {} finally { pollingHost = false; }
    }

    if (remoteState.connectedHost && remoteState.binding && !remoteState.busy && !pollingRemote) {
      pollingRemote = true;
      remotePollCounter++;
      try {
        const snap = await client.command(remoteState.connectedHost, remoteState.binding, 'status');
        const changedTrack = !remoteState.snapshot || remoteState.snapshot.id !== snap.id;
        remoteState.snapshot = snap;
        remoteState.warning = null;
        if (changedTrack || remotePollCounter % 4 === 0) {
          try {
            remoteState.queue = await client.command(remoteState.connectedHost, remoteState.binding, 'queue');
          } catch {}
        }
        emitRemote();
      } catch (err) {
        if (err && err.status === 401) {
          remoteState.warning = '远程设备已取消授权，请重新配对';
        } else {
          remoteState.warning = '远程设备暂时无响应，正在重试…';
          try {
            const found = await client.discover(record.id, 900);
            const refreshed = found.find(h => h.id === remoteState.connectedHost.id);
            if (refreshed && refreshed.address !== remoteState.connectedHost.address) {
              remoteState.connectedHost = refreshed;
            }
          } catch {}
        }
        emitRemote();
      } finally {
        pollingRemote = false;
      }
    }
  }, 1500);

  input.once('close', () => {
    clearInterval(ticker);
    if (server) server.close();
    process.exit(0);
  });
  emitRemote();
  send({ type: 'ready', hostReady: Boolean(server), hostId: record.id });
}

main().catch(error => {
  send({ type: 'notice', message: error.message });
  process.exitCode = 1;
});
