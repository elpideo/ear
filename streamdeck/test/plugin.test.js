'use strict';
// Tests du plugin Stream Deck : `node --test streamdeck/test/`.

const assert = require('node:assert/strict');
const { spawn } = require('node:child_process');
const crypto = require('node:crypto');
const { EventEmitter, once } = require('node:events');
const fs = require('node:fs');
const net = require('node:net');
const os = require('node:os');
const path = require('node:path');
const { test } = require('node:test');

const file = path.join(__dirname, '..', 'fr.elpideo.ear.sdPlugin', 'bin', 'plugin.js');
const plugin = require(file);
const { ACTIONS } = plugin;

/// Faux Stream Deck : le serveur WebSocket auquel le plugin se présente.
/// Émet « message » pour chaque message reçu ; `send` en envoie un.
function fakeDeck() {
  const deck = new EventEmitter();
  deck.messages = [];
  deck.server = net.createServer((socket) => {
    let pending = Buffer.alloc(0);
    let open = false;
    deck.socket = socket;
    socket.on('error', () => {});
    socket.on('data', (chunk) => {
      pending = Buffer.concat([pending, chunk]);
      if (!open) {
        const end = pending.indexOf('\r\n\r\n');
        if (end < 0) return;
        const head = pending.subarray(0, end).toString();
        pending = pending.subarray(end + 4);
        const key = /sec-websocket-key: *(\S+)/i.exec(head)[1];
        const accept = crypto
          .createHash('sha1')
          .update(`${key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11`)
          .digest('base64');
        socket.write(
          'HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\n' +
            `Connection: Upgrade\r\nSec-WebSocket-Accept: ${accept}\r\n\r\n`,
        );
        open = true;
      }
      for (let frame; (frame = plugin.readFrame(pending)); ) {
        pending = pending.subarray(frame.length);
        if (frame.opcode === 0x8) socket.end();
        if (frame.opcode === 0x1) {
          let message;
          try {
            message = JSON.parse(frame.payload.toString('utf8'));
          } catch {
            message = frame.payload.toString('utf8');
          }
          deck.messages.push(message);
          deck.emit('message', message);
        }
      }
    });
  });
  deck.send = (message) => {
    const text = typeof message === 'string' ? message : JSON.stringify(message);
    deck.socket.write(plugin.writeFrame(0x1, Buffer.from(text), false));
  };
  /// Attend un message qui satisfait `wanted`, parmi ceux reçus depuis `from`.
  deck.wait = (wanted, from = 0) =>
    new Promise((resolve, reject) => {
      const found = deck.messages.slice(from).find(wanted);
      if (found) return resolve(found);
      const timer = setTimeout(() => {
        deck.off('message', listen);
        reject(new Error('message attendu jamais reçu'));
      }, 5000);
      const listen = (message) => {
        if (!wanted(message)) return;
        clearTimeout(timer);
        deck.off('message', listen);
        resolve(message);
      };
      deck.on('message', listen);
    });
  deck.close = () => {
    if (deck.socket) deck.socket.destroy();
    deck.server.close();
  };
  deck.listen = async () => {
    deck.server.listen(0, '127.0.0.1');
    await once(deck.server, 'listening');
    return deck.server.address().port;
  };
  return deck;
}

/// Image envoyée à une touche, décodée.
const imageOf = (message) => decodeURIComponent(message.payload.image.replace(/^data:image\/svg\+xml,/, ''));
const imageFor = (context, part) => (m) =>
  m.event === 'setImage' && m.context === context && (!part || imageOf(m).includes(part));

test('la connexion locale suit la règle d\'Ear', () => {
  assert.equal(
    plugin.socketPath('/Users/moi', '/tmp/x'),
    '/Users/moi/Library/Application Support/Ear/ear.sock',
  );
  const long = `/Users/${'x'.repeat(70)}`;
  assert.equal(plugin.socketPath(long, '/tmp/x'), '/tmp/x/ear.sock');
});

test('un titre tient sur la touche', () => {
  assert.deepEqual(plugin.titleLayout('Basse'), { size: 30, lines: ['Basse'] });
  const two = plugin.titleLayout('Couplet et pont');
  assert.deepEqual(two.lines, ['Couplet', 'et pont']);
  // Un mot trop long pour la plus petite taille est coupé, et le titre
  // s'arrête à trois lignes.
  const long = plugin.titleLayout('Anticonstitutionnellement long titre de groupe ici');
  assert.equal(long.size, 18);
  assert.equal(long.lines.length, 3);
  assert.ok(long.lines[2].endsWith('…'));
  assert.ok(long.lines.every((line) => line.length <= 12));
  assert.deepEqual(plugin.titleLayout('').lines, []);
});

test('les touches de la Box se remplissent dans le sens de la lecture', () => {
  const key = (action, device, row, column) => ({ action, device, row, column });
  const keys = new Map([
    ['d', key(ACTIONS.box, 'xl', 1, 0)],
    ['b', key(ACTIONS.box, 'xl', 0, 3)],
    ['play', key(ACTIONS.play, 'xl', 0, 0)],
    ['a', key(ACTIONS.box, 'xl', 0, 1)],
    ['c', key(ACTIONS.box, 'xl', 0, 7)],
    ['autre', key(ACTIONS.box, 'mini', 1, 1)],
  ]);
  const ranks = plugin.boxRanks(keys);
  assert.deepEqual(
    ['a', 'b', 'c', 'd', 'autre', 'play'].map((context) => ranks.get(context)),
    [0, 1, 2, 3, 0, undefined],
  );
});

test('une touche montre son bouton, allumé ou non', () => {
  const group = { group: 1, title: 'Voix & <chœur>', tracks: 2, lit: true, muted: false };
  const lit = plugin.boxImage(group);
  assert.ok(lit.includes('Voix &amp;') && lit.includes('&lt;chœur&gt;'), 'le titre est échappé');
  assert.ok(lit.includes('2 pistes'));
  assert.notEqual(lit, plugin.boxImage({ ...group, lit: false }));
  assert.notEqual(lit, plugin.boxImage({ ...group, muted: true }));
  const track = plugin.boxImage({ track: [4], title: 'Basse', tracks: 1, lit: true, muted: false });
  assert.ok(track.includes('#4AB8A0') && !track.includes('piste'));
  // La couleur que donne Ear, si c'en est une.
  assert.ok(plugin.boxImage({ ...group, color: '#FF5C8A' }).includes('#FF5C8A'));
  assert.equal(plugin.boxImage({ ...group, color: 'red"/>' }), lit);
  // Ce que montre chaque action, et Ear absent.
  const state = { playing: true, bar: 3, beat: 2, buttons: [group] };
  const box = { action: ACTIONS.box };
  assert.equal(plugin.keyImage(box, 0, state), lit);
  assert.equal(plugin.keyImage(box, 1, state), plugin.emptyImage());
  assert.ok(plugin.keyImage({ action: ACTIONS.play }, undefined, state).includes('3.2'));
  assert.notEqual(
    plugin.keyImage({ action: ACTIONS.stop }, undefined, state),
    plugin.keyImage({ action: ACTIONS.stop }, undefined, { ...state, playing: false }),
  );
  assert.ok(plugin.keyImage(box, 0, null, 'fermé').includes('fermé'));
});

test('les trames WebSocket sont celles d\'un vrai client', { skip: typeof WebSocket !== 'function' }, async () => {
  // Le faux Stream Deck des tests lit et écrit avec les fonctions du plugin :
  // un client de référence (celui de Node) s'y connecte, pour toutes les
  // longueurs de trame.
  const deck = fakeDeck();
  const port = await deck.listen();
  const client = new WebSocket(`ws://127.0.0.1:${port}`);
  await once(client, 'open');
  for (const size of [5, 300, 70000]) {
    const text = 'é'.repeat(size);
    const from = deck.messages.length;
    client.send(text);
    assert.equal(await deck.wait(() => true, from), text);
    const back = once(client, 'message');
    deck.send(text);
    assert.equal((await back)[0].data, text);
  }
  client.close();
  await once(client, 'close');
  deck.close();
});

test('le plugin montre la Box d\'Ear et y appuie', async () => {
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'ear-deck-'));
  const socket = plugin.socketPath(folder, folder);
  fs.mkdirSync(path.dirname(socket), { recursive: true });
  // Faux Ear : il répond à la demande `deck`, et retient les demandes.
  const state = {
    playing: false,
    bar: null,
    beat: null,
    buttons: [
      { group: 1, title: 'Refrain', tracks: 2, lit: false, muted: false },
      { track: [7], title: 'Basse', tracks: 1, lit: true, muted: false },
    ],
  };
  const asked = [];
  const clients = new Set();
  let refuse = false;
  let back = null;
  const ear = net.createServer((client) => {
    clients.add(client);
    client.setEncoding('utf8');
    client.on('error', () => {});
    let buffer = '';
    client.on('data', (chunk) => {
      buffer += chunk;
      for (let end; (end = buffer.indexOf('\n')) >= 0; ) {
        const { tool, args } = JSON.parse(buffer.slice(0, end));
        buffer = buffer.slice(end + 1);
        assert.equal(tool, 'deck');
        let reply = null;
        if (args.press) {
          asked.push(args);
          const button = state.buttons.find(
            (b) => b.group === args.press.group && String(b.track) === String(args.press.track),
          );
          if (button && !refuse) button.lit = !button.lit;
          else reply = { ok: false, error: "ce bouton n'est plus dans la Box" };
        }
        if (args.play !== undefined) {
          asked.push(args);
          state.playing = args.play === 'toggle' ? !state.playing : args.play;
          [state.bar, state.beat] = state.playing ? [5, 3] : [null, null];
        }
        reply ??= { ok: true, text: JSON.stringify(state) };
        client.write(`${JSON.stringify(reply)}\n`);
      }
    });
  });
  ear.listen(socket);
  await once(ear, 'listening');

  const deck = fakeDeck();
  const port = await deck.listen();
  const args = ['-port', String(port), '-pluginUUID', 'abc', '-registerEvent', 'registerPlugin', '-info', '{}'];
  const env = { ...process.env, HOME: folder, TMPDIR: folder };
  const child = spawn(process.execPath, [file, ...args], { env, stdio: 'inherit' });
  try {
    assert.deepEqual(await deck.wait((m) => m.event === 'registerPlugin'), {
      event: 'registerPlugin',
      uuid: 'abc',
    });
    // Trois touches « Box » données dans le désordre, puis lecture et arrêt.
    const appear = (context, action, row, column) =>
      deck.send({
        event: 'willAppear',
        action,
        context,
        device: 'xl',
        payload: { controller: 'Keypad', coordinates: { column, row }, isInMultiAction: false, settings: {} },
      });
    appear('k2', ACTIONS.box, 0, 2);
    appear('k3', ACTIONS.box, 1, 0);
    appear('k1', ACTIONS.box, 0, 1);
    appear('play', ACTIONS.play, 3, 0);
    appear('stop', ACTIONS.stop, 3, 1);
    const first = await deck.wait(imageFor('k1', 'Refrain'));
    assert.equal(first.payload.target, 0);
    assert.equal(imageOf(first), plugin.boxImage(state.buttons[0]));
    await deck.wait(imageFor('k2', 'Basse'));
    await deck.wait((m) => imageFor('k3')(m) && imageOf(m) === plugin.emptyImage());
    await deck.wait((m) => imageFor('play')(m) && imageOf(m) === plugin.playImage({ playing: false }));
    // Un appui sur la première touche allume le groupe dans Ear.
    let from = deck.messages.length;
    deck.send({ event: 'keyDown', action: ACTIONS.box, context: 'k1', device: 'xl', payload: {} });
    const lit = await deck.wait(imageFor('k1'), from);
    assert.deepEqual(asked.pop(), { press: { group: 1 } });
    assert.equal(imageOf(lit), plugin.boxImage({ ...state.buttons[0], lit: true }));
    // Sur la deuxième, la piste seule s'éteint.
    from = deck.messages.length;
    deck.send({ event: 'keyDown', action: ACTIONS.box, context: 'k2', device: 'xl', payload: {} });
    await deck.wait(imageFor('k2'), from);
    assert.deepEqual(asked.pop(), { press: { track: [7] } });
    assert.equal(state.buttons[1].lit, false);
    // Une touche vide ne demande rien.
    deck.send({ event: 'keyDown', action: ACTIONS.box, context: 'k3', device: 'xl', payload: {} });
    // Lecture, puis arrêt.
    from = deck.messages.length;
    deck.send({ event: 'keyDown', action: ACTIONS.play, context: 'play', device: 'xl', payload: {} });
    assert.ok(imageOf(await deck.wait(imageFor('play'), from)).includes('5.3'));
    assert.deepEqual(asked.pop(), { play: 'toggle' });
    await deck.wait(imageFor('stop'), from);
    from = deck.messages.length;
    deck.send({ event: 'keyDown', action: ACTIONS.stop, context: 'stop', device: 'xl', payload: {} });
    await deck.wait(imageFor('play'), from);
    assert.deepEqual(asked, [{ play: false }], 'la touche vide n\'a rien demandé');
    assert.equal(state.playing, false);
    // Une touche retirée : les suivantes remontent d'un rang.
    from = deck.messages.length;
    deck.send({ event: 'willDisappear', action: ACTIONS.box, context: 'k1', device: 'xl', payload: {} });
    await deck.wait(imageFor('k2', 'Refrain'), from);
    await deck.wait(imageFor('k3', 'Basse'), from);
    // Un appui qu'Ear refuse (le bouton n'est plus dans la Box) : la touche
    // le signale.
    refuse = true;
    from = deck.messages.length;
    deck.send({ event: 'keyDown', action: ACTIONS.box, context: 'k3', device: 'xl', payload: {} });
    await deck.wait((m) => m.event === 'showAlert' && m.context === 'k3', from);
    await deck.wait((m) => m.event === 'logMessage' && m.payload.message.includes('plus dans la Box'), from);
    // Ear se ferme : toutes les touches le disent ; il revient : elles aussi.
    from = deck.messages.length;
    ear.close();
    for (const client of clients) client.destroy();
    await deck.wait(imageFor('k2', 'fermé'), from);
    await deck.wait(imageFor('play', 'fermé'), from);
    from = deck.messages.length;
    deck.send({ event: 'keyDown', action: ACTIONS.play, context: 'play', device: 'xl', payload: {} });
    await deck.wait((m) => m.event === 'showAlert' && m.context === 'play', from);
    // Il revient, mais c'est un Ear d'avant le plugin, qui ne connaît pas
    // la demande.
    back = net.createServer((client) => {
      clients.add(client);
      client.on('error', () => {});
      client.on('data', () => client.write(`${JSON.stringify({ ok: false, error: 'outil inconnu : deck' })}\n`));
    });
    back.listen(socket);
    await once(back, 'listening');
    await deck.wait(imageFor('k2', 'à mettre à jour'), from);
    // Stream Deck se ferme : le plugin s'arrête.
    const exited = once(child, 'exit');
    deck.socket.destroy();
    assert.deepEqual((await exited)[0], 0);
  } finally {
    child.kill();
    deck.close();
    ear.close();
    if (back) back.close();
    for (const client of clients) client.destroy();
    fs.rmSync(folder, { recursive: true, force: true });
  }
});
