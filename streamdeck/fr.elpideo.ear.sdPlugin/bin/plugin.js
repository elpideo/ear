'use strict';
// Plugin Stream Deck d'Ear : les touches montrent les boutons de la « Box »
// et pilotent la lecture.
//
// Il parle à l'application Stream Deck par le WebSocket qu'elle lui ouvre, et
// à Ear par sa connexion locale (`ear.sock`, voir `crates/ear-app/src/remote.rs`)
// avec la demande `deck` : sans argument, elle rend ce qu'il faut montrer ;
// `press` appuie sur un bouton de la « Box », `play` lance ou arrête la
// lecture. Ear doit être ouvert ; le plugin l'attend et le retrouve seul.
//
// Sans dépendance : un seul fichier, lancé tel quel par le Node.js de Stream
// Deck (version 20, qui n'a pas de WebSocket intégré, d'où le client ci-dessous).

const crypto = require('node:crypto');
const net = require('node:net');
const os = require('node:os');
const path = require('node:path');

const ACTIONS = {
  box: 'fr.elpideo.ear.box',
  play: 'fr.elpideo.ear.play',
  stop: 'fr.elpideo.ear.stop',
};

/// Intervalle entre deux relevés d'Ear, et entre deux essais de connexion.
const POLL_MS = 100;
const RETRY_MS = 1000;

/// Connexion locale qu'ouvre Ear : même règle que `socket_path` dans
/// `ear-app` et `ear-mcp` (un chemin de moins de 100 octets, sinon le dossier
/// temporaire).
function socketPath(home = os.homedir(), tmp = os.tmpdir()) {
  const data = path.join(home, 'Library', 'Application Support', 'Ear', 'ear.sock');
  return Buffer.byteLength(data) < 100 ? data : path.join(tmp, 'ear.sock');
}

// ---------------------------------------------------------------- WebSocket

/// Lit une trame WebSocket au début de `buffer` ; `null` s'il en manque.
function readFrame(buffer) {
  if (buffer.length < 2) return null;
  const fin = (buffer[0] & 0x80) !== 0;
  const opcode = buffer[0] & 0x0f;
  const masked = (buffer[1] & 0x80) !== 0;
  let size = buffer[1] & 0x7f;
  let at = 2;
  if (size === 126) {
    if (buffer.length < 4) return null;
    size = buffer.readUInt16BE(2);
    at = 4;
  } else if (size === 127) {
    if (buffer.length < 10) return null;
    size = Number(buffer.readBigUInt64BE(2));
    at = 10;
  }
  if (buffer.length < at + (masked ? 4 : 0) + size) return null;
  let payload = buffer.subarray(at, at + size);
  if (masked) {
    const mask = buffer.subarray(at, at + 4);
    at += 4;
    payload = Buffer.from(buffer.subarray(at, at + size));
    for (let i = 0; i < size; i++) payload[i] ^= mask[i & 3];
  }
  return { fin, opcode, payload, length: at + size };
}

/// Écrit une trame WebSocket entière ; un client masque les siennes.
function writeFrame(opcode, payload, masked) {
  const size = payload.length;
  let head;
  if (size < 126) {
    head = Buffer.from([0x80 | opcode, size]);
  } else if (size < 65536) {
    head = Buffer.alloc(4);
    head[0] = 0x80 | opcode;
    head[1] = 126;
    head.writeUInt16BE(size, 2);
  } else {
    head = Buffer.alloc(10);
    head[0] = 0x80 | opcode;
    head[1] = 127;
    head.writeBigUInt64BE(BigInt(size), 2);
  }
  if (!masked) return Buffer.concat([head, payload]);
  head[1] |= 0x80;
  const mask = crypto.randomBytes(4);
  const hidden = Buffer.from(payload);
  for (let i = 0; i < size; i++) hidden[i] ^= mask[i & 3];
  return Buffer.concat([head, mask, hidden]);
}

/// Client WebSocket réduit à ce qu'il faut pour Stream Deck : des messages
/// JSON en texte, dans les deux sens.
class DeckLink {
  constructor(port, { onOpen, onMessage, onClose }) {
    this.handlers = { onOpen, onMessage, onClose };
    this.pending = Buffer.alloc(0);
    this.open = false;
    this.parts = [];
    const key = crypto.randomBytes(16).toString('base64');
    this.socket = net.createConnection(port, '127.0.0.1');
    this.socket.on('connect', () => {
      this.socket.write(
        `GET / HTTP/1.1\r\nHost: 127.0.0.1:${port}\r\nUpgrade: websocket\r\n` +
          `Connection: Upgrade\r\nSec-WebSocket-Key: ${key}\r\nSec-WebSocket-Version: 13\r\n\r\n`,
      );
    });
    this.socket.on('data', (chunk) => {
      this.pending = Buffer.concat([this.pending, chunk]);
      this.read();
    });
    this.socket.on('error', () => {});
    this.socket.on('close', () => this.handlers.onClose());
  }

  read() {
    if (!this.open) {
      const end = this.pending.indexOf('\r\n\r\n');
      if (end < 0) return;
      const head = this.pending.subarray(0, end).toString('latin1');
      this.pending = this.pending.subarray(end + 4);
      if (!/^HTTP\/1\.1 101/.test(head)) {
        this.socket.destroy();
        return;
      }
      this.open = true;
      this.handlers.onOpen();
    }
    for (;;) {
      const frame = readFrame(this.pending);
      if (!frame) return;
      this.pending = this.pending.subarray(frame.length);
      switch (frame.opcode) {
        case 0x0: // suite d'un message
        case 0x1: // texte
          this.parts.push(frame.payload);
          if (frame.fin) {
            const text = Buffer.concat(this.parts).toString('utf8');
            this.parts = [];
            let message;
            try {
              message = JSON.parse(text);
            } catch {
              break;
            }
            this.handlers.onMessage(message);
          }
          break;
        case 0x8: // fermeture
          this.socket.end(writeFrame(0x8, frame.payload, true));
          return;
        case 0x9: // ping
          this.socket.write(writeFrame(0xa, frame.payload, true));
          break;
        default:
          break;
      }
    }
  }

  send(message) {
    if (this.open) this.socket.write(writeFrame(0x1, Buffer.from(JSON.stringify(message)), true));
  }
}

// ---------------------------------------------------------------------- Ear

/// Connexion à l'application Ear ouverte : une demande `deck` par ligne, une
/// réponse par ligne, dans l'ordre.
class EarLink {
  constructor(file, onChange) {
    this.file = file;
    this.onChange = onChange;
    this.socket = null;
    this.connected = false;
    this.waiting = [];
    this.buffer = '';
  }

  connect() {
    if (this.socket) return;
    const socket = net.createConnection(this.file);
    this.socket = socket;
    socket.setEncoding('utf8');
    socket.on('connect', () => {
      this.connected = true;
      this.onChange();
    });
    socket.on('data', (chunk) => {
      this.buffer += chunk;
      for (let end; (end = this.buffer.indexOf('\n')) >= 0; ) {
        const line = this.buffer.slice(0, end);
        this.buffer = this.buffer.slice(end + 1);
        const waiter = this.waiting.shift();
        if (waiter) waiter(line);
      }
    });
    socket.on('error', () => {});
    socket.on('close', () => {
      const was = this.connected;
      this.socket = null;
      this.connected = false;
      this.buffer = '';
      for (const waiter of this.waiting.splice(0)) waiter(null);
      if (was) this.onChange();
    });
  }

  get busy() {
    return this.waiting.length > 0;
  }

  /// Fait la demande `deck` ; rend ce qu'Ear montre après elle.
  ask(args) {
    return new Promise((resolve, reject) => {
      if (!this.connected) {
        reject(new Error("Ear n'est pas ouvert"));
        return;
      }
      this.waiting.push((line) => {
        if (line === null) {
          reject(new Error("Ear s'est fermé"));
          return;
        }
        try {
          const reply = JSON.parse(line);
          if (reply.ok) resolve(JSON.parse(reply.text));
          else reject(new Error(reply.error || 'erreur inconnue'));
        } catch (error) {
          reject(error);
        }
      });
      this.socket.write(`${JSON.stringify({ tool: 'deck', args })}\n`);
    });
  }
}

// ------------------------------------------------------------------- Images

const COLORS = {
  // Un bouton dont Ear ne dit pas la couleur : un groupe de pistes, une
  // piste seule.
  group: '#F29D35',
  track: '#4AB8A0',
  back: '#19191B',
  ink: '#141414',
  light: '#E8E8E8',
  dim: '#77777C',
};
const FONT = 'font-family="Helvetica Neue" font-weight="bold"';

function esc(text) {
  return String(text).replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);
}

function svg(body) {
  return `<svg xmlns="http://www.w3.org/2000/svg" width="144" height="144" viewBox="0 0 144 144">${body}</svg>`;
}

/// Coupe `words` en lignes d'au plus `max` caractères ; `split` dit si un mot
/// trop long a dû être coupé.
function wrap(words, max) {
  const lines = [];
  let split = false;
  for (let word of words) {
    while (word.length > max) {
      split = true;
      const last = lines[lines.length - 1];
      if (last !== undefined && last.length + 2 < max) {
        // Le début du mot finit la ligne en cours.
        const room = max - last.length - 1;
        lines[lines.length - 1] = `${last} ${word.slice(0, room)}`;
        word = word.slice(room);
      } else {
        lines.push(word.slice(0, max));
        word = word.slice(max);
      }
    }
    const last = lines[lines.length - 1];
    if (last !== undefined && last.length + 1 + word.length <= max) {
      lines[lines.length - 1] = `${last} ${word}`;
    } else if (word) {
      lines.push(word);
    }
  }
  return { lines, split };
}

/// Le titre d'un bouton sur une touche : ses lignes et la taille du texte, la
/// plus grande où il tient sans couper de mot.
function titleLayout(title, maxLines = 3) {
  const words = String(title).trim().split(/\s+/).filter(Boolean);
  const sizes = [30, 26, 22, 18];
  const room = (size) => Math.floor(128 / (0.58 * size));
  for (const size of sizes) {
    const { lines, split } = wrap(words, room(size));
    if (!split && lines.length <= maxLines) return { size, lines };
  }
  const size = sizes[sizes.length - 1];
  const { lines } = wrap(words, room(size));
  if (lines.length > maxLines) {
    lines.length = maxLines;
    lines[maxLines - 1] = `${lines[maxLines - 1].slice(0, room(size) - 1)}…`;
  }
  return { size, lines };
}

/// Lignes de texte centrées autour de la hauteur `middle`.
function textBlock(lines, size, middle, fill) {
  const step = size * 1.16;
  const first = middle - ((lines.length - 1) * step) / 2 + size * 0.36;
  return lines
    .map(
      (line, i) =>
        `<text x="72" y="${(first + i * step).toFixed(1)}" text-anchor="middle" ${FONT} font-size="${size}" fill="${fill}">${esc(line)}</text>`,
    )
    .join('');
}

/// Un bouton de la « Box » : plein quand il est allumé, cerné sinon, comme
/// dans Ear, et de la couleur que ses pistes ont dans la frise.
function boxImage(button) {
  const group = 'group' in button;
  const given = /^#[0-9a-f]{6}$/i.test(button.color || '') ? button.color : null;
  const color = given || (group ? COLORS.group : COLORS.track);
  const ink = button.lit ? COLORS.ink : COLORS.light;
  const back = button.lit
    ? `<rect width="144" height="144" rx="18" fill="${color}"/>`
    : `<rect width="144" height="144" rx="18" fill="${COLORS.back}"/>` +
      `<rect x="4" y="4" width="136" height="136" rx="15" fill="none" stroke="${color}" stroke-width="6" stroke-opacity="0.6"/>`;
  const mark = button.lit
    ? `<polygon points="16,14 32,23.5 16,33" fill="${ink}" fill-opacity="0.8"/>`
    : `<rect x="16" y="15" width="15" height="15" rx="2" fill="${ink}" fill-opacity="0.6"/>`;
  const { size, lines } = titleLayout(button.title || '', 3);
  const title = textBlock(lines, size, group ? 70 : 76, ink);
  const count = group
    ? `<text x="72" y="130" text-anchor="middle" ${FONT} font-size="16" fill="${ink}" fill-opacity="0.75">${
        button.tracks === 1 ? '1 piste' : `${button.tracks} pistes`
      }</text>`
    : '';
  const face = back + mark + title + count;
  return svg(
    button.muted
      ? `<rect width="144" height="144" fill="#000000"/><g opacity="0.45">${face}</g>`
      : face,
  );
}

/// Une touche de la « Box » sans bouton à montrer.
function emptyImage() {
  return svg(
    `<rect width="144" height="144" rx="18" fill="${COLORS.back}"/>` +
      `<rect x="5" y="5" width="134" height="134" rx="14" fill="none" stroke="${COLORS.dim}" stroke-width="2" stroke-opacity="0.5" stroke-dasharray="6 8"/>`,
  );
}

/// Ear n'est pas ouvert, ou ne répond pas à la demande.
function offlineImage(note = 'fermé') {
  return svg(
    `<rect width="144" height="144" rx="18" fill="${COLORS.back}"/>` +
      `<text x="72" y="70" text-anchor="middle" ${FONT} font-size="34" fill="${COLORS.dim}">Ear</text>` +
      `<text x="72" y="100" text-anchor="middle" ${FONT} font-size="${note.length > 10 ? 15 : 19}" fill="${COLORS.dim}">${esc(note)}</text>`,
  );
}

/// Touche « Lecture / Arrêt » : ▶ à l'arrêt ; en lecture, ■ avec la mesure
/// et le temps joués, pleine au premier temps de la mesure.
function playImage(state) {
  if (!state.playing) {
    return svg(
      `<rect width="144" height="144" rx="18" fill="${COLORS.back}"/>` +
        `<polygon points="50,36 108,72 50,108" fill="${COLORS.group}"/>`,
    );
  }
  const downbeat = state.beat === 1;
  const ink = downbeat ? COLORS.ink : COLORS.light;
  const back = downbeat
    ? `<rect width="144" height="144" rx="18" fill="${COLORS.group}"/>`
    : `<rect width="144" height="144" rx="18" fill="${COLORS.back}"/>` +
      `<rect x="4" y="4" width="136" height="136" rx="15" fill="none" stroke="${COLORS.group}" stroke-width="6"/>`;
  const place =
    state.bar == null
      ? ''
      : `<text x="72" y="124" text-anchor="middle" ${FONT} font-size="30" fill="${ink}">${state.bar}.${state.beat}</text>`;
  const top = state.bar == null ? 47 : 30;
  return svg(`${back}<rect x="47" y="${top}" width="50" height="50" rx="6" fill="${ink}"/>${place}`);
}

/// Touche « Arrêt » : éteinte quand rien ne joue.
function stopImage(state) {
  const fill = state.playing ? COLORS.light : COLORS.dim;
  return svg(
    `<rect width="144" height="144" rx="18" fill="${COLORS.back}"/>` +
      `<rect x="44" y="44" width="56" height="56" rx="6" fill="${fill}"/>`,
  );
}

/// Rang, dans la « Box », de chaque touche « Bouton de la Box » affichée :
/// sur chaque appareil, elles se remplissent dans le sens de la lecture.
function boxRanks(keys) {
  const devices = new Map();
  for (const [context, key] of keys) {
    if (key.action !== ACTIONS.box || key.row == null) continue;
    if (!devices.has(key.device)) devices.set(key.device, []);
    devices.get(key.device).push([context, key]);
  }
  const ranks = new Map();
  for (const shown of devices.values()) {
    shown.sort(([, a], [, b]) => a.row - b.row || a.column - b.column);
    shown.forEach(([context], rank) => ranks.set(context, rank));
  }
  return ranks;
}

/// Image d'une touche pour ce que montre Ear (`null` : Ear absent).
function keyImage(key, rank, state, note) {
  if (!state) return offlineImage(note);
  switch (key.action) {
    case ACTIONS.play:
      return playImage(state);
    case ACTIONS.stop:
      return stopImage(state);
    default: {
      const button = rank === undefined ? undefined : state.buttons[rank];
      return button ? boxImage(button) : emptyImage();
    }
  }
}

// ------------------------------------------------------------------- Plugin

/// Lance le plugin avec les arguments que lui donne Stream Deck.
function start({ port, uuid, registerEvent, socket = socketPath(), onExit = () => process.exit(0) }) {
  /// Touches affichées : leur action, leur place, et l'image déjà envoyée.
  const keys = new Map();
  /// Ce que montre Ear ; `null` tant qu'il n'a pas répondu.
  let state = null;
  let note = 'fermé';
  let lastTry = 0;

  const deck = new DeckLink(port, {
    onOpen: () => deck.send({ event: registerEvent, uuid }),
    onMessage: (message) => onDeckMessage(message),
    onClose: () => {
      clearInterval(timer);
      onExit();
    },
  });
  const ear = new EarLink(socket, () => {
    if (ear.connected) {
      log('Ear est là');
      poll();
    } else {
      log("Ear s'est fermé");
      forget('fermé');
    }
  });

  function log(message) {
    deck.send({ event: 'logMessage', payload: { message: `Ear : ${message}` } });
  }

  function render() {
    const ranks = boxRanks(keys);
    for (const [context, key] of keys) {
      const image = keyImage(key, ranks.get(context), state, note);
      if (image === key.image) continue;
      key.image = image;
      deck.send({
        event: 'setImage',
        context,
        payload: { image: `data:image/svg+xml,${encodeURIComponent(image)}`, target: 0 },
      });
    }
  }

  function show(next) {
    state = next;
    render();
  }

  function forget(why) {
    state = null;
    note = why;
    render();
  }

  function poll() {
    if (!ear.connected || ear.busy) return;
    ear.ask({}).then(show, (error) => {
      // Un Ear d'avant le plugin ne connaît pas la demande.
      const old = /inconnu/.test(error.message);
      if (old && note !== 'à mettre à jour') log(`demande refusée : ${error.message}`);
      forget(old ? 'à mettre à jour' : 'fermé');
    });
  }

  function tick() {
    if (keys.size === 0) return;
    if (ear.connected) {
      poll();
    } else if (!ear.socket && Date.now() - lastTry >= RETRY_MS) {
      lastTry = Date.now();
      ear.connect();
    }
  }

  function press({ action, context }) {
    let args;
    if (action === ACTIONS.play) {
      args = { play: 'toggle' };
    } else if (action === ACTIONS.stop) {
      args = { play: false };
    } else {
      const button = state && state.buttons[boxRanks(keys).get(context)];
      if (!button) return;
      args = { press: 'group' in button ? { group: button.group } : { track: button.track } };
    }
    ear.ask(args).then(show, (error) => {
      log(`appui refusé : ${error.message}`);
      deck.send({ event: 'showAlert', context });
    });
  }

  function onDeckMessage({ event, action, context, device, payload = {} }) {
    switch (event) {
      case 'willAppear': {
        const at = payload.coordinates;
        keys.set(context, { action, device, row: at ? at.row : null, column: at ? at.column : null, image: null });
        render();
        tick();
        break;
      }
      case 'willDisappear':
        keys.delete(context);
        render();
        break;
      case 'keyDown':
        press({ action, context });
        break;
      default:
        break;
    }
  }

  const timer = setInterval(tick, POLL_MS);
  return { stop: () => clearInterval(timer) };
}

if (require.main === module) {
  // Stream Deck : -port … -pluginUUID … -registerEvent … -info …
  const args = {};
  for (let i = 2; i + 1 < process.argv.length; i += 2) {
    args[process.argv[i].replace(/^-+/, '')] = process.argv[i + 1];
  }
  start({ port: Number(args.port), uuid: args.pluginUUID, registerEvent: args.registerEvent });
}

module.exports = {
  ACTIONS,
  boxImage,
  boxRanks,
  emptyImage,
  keyImage,
  offlineImage,
  playImage,
  readFrame,
  socketPath,
  start,
  stopImage,
  titleLayout,
  writeFrame,
};
