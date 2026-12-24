"use strict";
// The same as src/seal.rs: XChaCha20-Poly1305 and HChaCha20. A browser only lends its own hands to pages
// with a certificate, and nobody can have one for a computer at home.
const Seal = (() => {
  const words = (b, at, n) => {
    const w = new Uint32Array(n);
    for (let i = 0; i < n; i++, at += 4) w[i] = b[at] | b[at + 1] << 8 | b[at + 2] << 16 | b[at + 3] << 24;
    return w;
  };
  const bytes = (w) => {
    const b = new Uint8Array(w.length * 4);
    w.forEach((v, i) => { b[4 * i] = v; b[4 * i + 1] = v >>> 8; b[4 * i + 2] = v >>> 16; b[4 * i + 3] = v >>> 24; });
    return b;
  };
  const SIGMA = [0x61707865, 0x3320646e, 0x79622d32, 0x6b206574];

  // Mixes the 16 words of `x` into `out`, and adds them again if `more` says so.
  function rounds(x, out, more) {
    let a = x[0], b = x[1], c = x[2], d = x[3], e = x[4], f = x[5], g = x[6], h = x[7];
    let i = x[8], j = x[9], k = x[10], l = x[11], m = x[12], n = x[13], o = x[14], p = x[15];
    for (let r = 0; r < 10; r++) {
      a = a + e | 0; m ^= a; m = m << 16 | m >>> 16; i = i + m | 0; e ^= i; e = e << 12 | e >>> 20;
      a = a + e | 0; m ^= a; m = m << 8 | m >>> 24; i = i + m | 0; e ^= i; e = e << 7 | e >>> 25;
      b = b + f | 0; n ^= b; n = n << 16 | n >>> 16; j = j + n | 0; f ^= j; f = f << 12 | f >>> 20;
      b = b + f | 0; n ^= b; n = n << 8 | n >>> 24; j = j + n | 0; f ^= j; f = f << 7 | f >>> 25;
      c = c + g | 0; o ^= c; o = o << 16 | o >>> 16; k = k + o | 0; g ^= k; g = g << 12 | g >>> 20;
      c = c + g | 0; o ^= c; o = o << 8 | o >>> 24; k = k + o | 0; g ^= k; g = g << 7 | g >>> 25;
      d = d + h | 0; p ^= d; p = p << 16 | p >>> 16; l = l + p | 0; h ^= l; h = h << 12 | h >>> 20;
      d = d + h | 0; p ^= d; p = p << 8 | p >>> 24; l = l + p | 0; h ^= l; h = h << 7 | h >>> 25;
      a = a + f | 0; p ^= a; p = p << 16 | p >>> 16; k = k + p | 0; f ^= k; f = f << 12 | f >>> 20;
      a = a + f | 0; p ^= a; p = p << 8 | p >>> 24; k = k + p | 0; f ^= k; f = f << 7 | f >>> 25;
      b = b + g | 0; m ^= b; m = m << 16 | m >>> 16; l = l + m | 0; g ^= l; g = g << 12 | g >>> 20;
      b = b + g | 0; m ^= b; m = m << 8 | m >>> 24; l = l + m | 0; g ^= l; g = g << 7 | g >>> 25;
      c = c + h | 0; n ^= c; n = n << 16 | n >>> 16; i = i + n | 0; h ^= i; h = h << 12 | h >>> 20;
      c = c + h | 0; n ^= c; n = n << 8 | n >>> 24; i = i + n | 0; h ^= i; h = h << 7 | h >>> 25;
      d = d + e | 0; o ^= d; o = o << 16 | o >>> 16; j = j + o | 0; e ^= j; e = e << 12 | e >>> 20;
      d = d + e | 0; o ^= d; o = o << 8 | o >>> 24; j = j + o | 0; e ^= j; e = e << 7 | e >>> 25;
    }
    out[0] = a; out[1] = b; out[2] = c; out[3] = d; out[4] = e; out[5] = f; out[6] = g; out[7] = h;
    out[8] = i; out[9] = j; out[10] = k; out[11] = l; out[12] = m; out[13] = n; out[14] = o; out[15] = p;
    if (more) for (let r = 0; r < 16; r++) out[r] = out[r] + x[r] | 0;
  }

  const text = (s) => new TextEncoder().encode(s);

  function derive(key, what) {
    if (typeof what === "string") what = text(what);
    const x = new Int32Array(16);
    rounds(Int32Array.from([...SIGMA, ...words(key, 0, 8), ...words(what, 0, 4)]), x, false);
    return bytes(Int32Array.from([...x.slice(0, 4), ...x.slice(12)]));
  }

  function stream(key, counter, data) {
    const nonce = new Uint8Array(24);
    for (let i = 0, c = counter; i < 7; i++, c = Math.floor(c / 256)) nonce[i] = c % 256;
    const sub = derive(key, nonce.subarray(0, 16));
    const first = Int32Array.from([...SIGMA, ...words(sub, 0, 8), 0, 0, ...words(nonce, 16, 2)]);
    const out = new Int32Array(16);
    rounds(first, out, true);
    const tagKey = bytes(out).subarray(0, 32);
    const mask = new Uint8Array(out.buffer);
    const little = new Uint8Array(Uint32Array.of(1).buffer)[0] === 1;
    return [tagKey, () => {
      for (let at = 0, n = 1; at < data.length; at += 64, n++) {
        first[12] = n;
        rounds(first, out, true);
        const m = little ? mask : bytes(out);
        const end = Math.min(64, data.length - at);
        for (let i = 0; i < end; i++) data[at + i] ^= m[i];
      }
    }];
  }

  // Poly1305 with numbers of 13 bits, so that every sum fits into 32 bits.
  function tag(key, parts) {
    const r = new Uint16Array(10), h = new Uint16Array(10), d = new Float64Array(10);
    const split = (b, at, top, to) => {
      const w = (i) => b[at + 2 * i] | b[at + 2 * i + 1] << 8;
      const a = w(0), c = w(1), e = w(2), f = w(3), g = w(4), i = w(5), j = w(6), k = w(7);
      to[0] += a & 8191;
      to[1] += (a >>> 13 | c << 3) & 8191;
      to[2] += (c >>> 10 | e << 6) & 8191;
      to[3] += (e >>> 7 | f << 9) & 8191;
      to[4] += (f >>> 4 | g << 12) & 8191;
      to[5] += g >>> 1 & 8191;
      to[6] += (g >>> 14 | i << 2) & 8191;
      to[7] += (i >>> 11 | j << 5) & 8191;
      to[8] += (j >>> 8 | k << 8) & 8191;
      to[9] += k >>> 5 | top;
    };
    const k = key.slice(0, 32);
    for (const i of [3, 7, 11, 15]) k[i] &= 15;
    for (const i of [4, 8, 12]) k[i] &= 252;
    split(k, 0, 0, r);
    // A number that leaves at the top comes back below, five times as large.
    const table = new Uint32Array(20);
    for (let i = 0; i < 10; i++) { table[i] = 5 * r[i]; table[10 + i] = r[i]; }
    const [r0, r1, r2, r3, r4, r5, r6, r7, r8, r9] = table.subarray(10);
    const [, s1, s2, s3, s4, s5, s6, s7, s8, s9] = table;
    const last = new Uint8Array(16);
    const eat = (b, at) => {
      split(b, at, 2048, h);
      const a = h[0], c = h[1], e = h[2], f = h[3], g = h[4], i = h[5], j = h[6], l = h[7], m = h[8], n = h[9];
      d[0] = a * r0 + c * s9 + e * s8 + f * s7 + g * s6 + i * s5 + j * s4 + l * s3 + m * s2 + n * s1;
      d[1] = a * r1 + c * r0 + e * s9 + f * s8 + g * s7 + i * s6 + j * s5 + l * s4 + m * s3 + n * s2;
      d[2] = a * r2 + c * r1 + e * r0 + f * s9 + g * s8 + i * s7 + j * s6 + l * s5 + m * s4 + n * s3;
      d[3] = a * r3 + c * r2 + e * r1 + f * r0 + g * s9 + i * s8 + j * s7 + l * s6 + m * s5 + n * s4;
      d[4] = a * r4 + c * r3 + e * r2 + f * r1 + g * r0 + i * s9 + j * s8 + l * s7 + m * s6 + n * s5;
      d[5] = a * r5 + c * r4 + e * r3 + f * r2 + g * r1 + i * r0 + j * s9 + l * s8 + m * s7 + n * s6;
      d[6] = a * r6 + c * r5 + e * r4 + f * r3 + g * r2 + i * r1 + j * r0 + l * s9 + m * s8 + n * s7;
      d[7] = a * r7 + c * r6 + e * r5 + f * r4 + g * r3 + i * r2 + j * r1 + l * r0 + m * s9 + n * s8;
      d[8] = a * r8 + c * r7 + e * r6 + f * r5 + g * r4 + i * r3 + j * r2 + l * r1 + m * r0 + n * s9;
      d[9] = a * r9 + c * r8 + e * r7 + f * r6 + g * r5 + i * r4 + j * r3 + l * r2 + m * r1 + n * r0;
      let over = 0;
      for (let q = 0; q < 10; q++) { const v = d[q] + over; over = Math.floor(v / 8192); h[q] = v - over * 8192; }
      const low = h[0] + 5 * over;
      h[0] = low & 8191;
      h[1] += low >>> 13;
    };
    for (const p of parts) {
      const whole = p.length - p.length % 16;
      for (let at = 0; at < whole; at += 16) eat(p, at);
      if (whole < p.length) { last.fill(0); last.set(p.subarray(whole)); eat(last, 0); }
    }
    let n = 0n;
    for (let i = 9; i >= 0; i--) n = n * 8192n + BigInt(h[i]);
    n %= 2n ** 130n - 5n;
    let s = 0n;
    for (let i = 15; i >= 0; i--) s = s * 256n + BigInt(key[16 + i]);
    n += s;
    return Uint8Array.from({ length: 16 }, (_, i) => Number(n >> BigInt(8 * i) & 255n));
  }

  const lengths = (about, data) => bytes(Uint32Array.from([about.length, 0, data.length, 0]));

  function lock(key, counter, about, data) {
    const out = new Uint8Array(data.length + 16);
    out.set(data);
    const body = out.subarray(0, data.length);
    const [tagKey, run] = stream(key, counter, body);
    run();
    out.set(tag(tagKey, [about, body, lengths(about, body)]), data.length);
    return out;
  }

  function unlock(key, counter, about, all) {
    if (all.length < 16) return null;
    const body = all.slice(0, all.length - 16);
    const [tagKey, run] = stream(key, counter, body);
    const right = tag(tagKey, [about, body, lengths(about, body)]);
    let wrong = 0;
    for (let i = 0; i < 16; i++) wrong |= right[i] ^ all[body.length + i];
    if (wrong) return null;
    run();
    return body;
  }

  function fromAddress(s) {
    const b = atob(s.replace(/-/g, "+").replace(/_/g, "/"));
    return Uint8Array.from(b, (c) => c.charCodeAt(0));
  }

  return { derive, lock, unlock, fromAddress, text };
})();

// One visit to the computer.
class Visit {
  constructor(secret, device, name, post) {
    Object.assign(this, { secret, device, name, post, counter: 1 });
  }

  async begin() {
    const mine = crypto.getRandomValues(new Uint8Array(16));
    const hello = Seal.text(JSON.stringify({ name: this.name, device: this.device }));
    const locked = Seal.lock(Seal.derive(this.secret, "hale-send hello "), 0, mine, hello);
    const all = await this.post("/hello", join(mine, locked));
    const both = Seal.derive(Seal.derive(this.secret, mine), all.subarray(0, 16));
    this.id = all.slice(16, 24);
    this.out = Seal.derive(both, "hale-send phone ");
    this.in = Seal.derive(both, "hale-send here  ");
    const c = Seal.derive(both, "hale-send code  ");
    this.code = String(((c[0] | c[1] << 8 | c[2] << 16 | c[3] << 24) >>> 0) % 10000).padStart(4, "0");
    return this.open(0, all.subarray(24))[0].state;
  }

  open(counter, locked) {
    const all = Seal.unlock(this.in, counter, this.id, locked);
    if (!all) throw new Error("not from the computer");
    const n = all[0] | all[1] << 8 | all[2] << 16 | all[3] << 24;
    return [JSON.parse(new TextDecoder().decode(all.subarray(4, 4 + n))), all.subarray(4 + n)];
  }

  async say(order, piece = new Uint8Array(0)) {
    const counter = this.counter++;
    const words = Seal.text(JSON.stringify(order));
    const size = new Uint8Array(4);
    for (let i = 0; i < 4; i++) size[i] = words.length >>> 8 * i;
    const number = new Uint8Array(8);
    for (let i = 0, c = counter; i < 7; i++, c = Math.floor(c / 256)) number[i] = c % 256;
    const locked = Seal.lock(this.out, counter, this.id, join(size, words, piece));
    return this.open(counter, await this.post("/m", join(this.id, number, locked)));
  }
}

function join(...parts) {
  const all = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let at = 0;
  for (const p of parts) { all.set(p, at); at += p.length; }
  return all;
}
