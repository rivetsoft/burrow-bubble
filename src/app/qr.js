"use strict";
// A QR code for the pairing link, drawn as SVG: byte mode, error correction level M, versions 1 to 10 (up to 213 bytes).
function qrSvg(text) {
  // Per version: error correction codewords per block, then (blocks, data codewords) for each group.
  const BLOCKS = [null, [10, 1, 16], [16, 1, 28], [26, 1, 44], [18, 2, 32], [24, 2, 43], [16, 4, 27], [18, 4, 31], [22, 2, 38, 2, 39], [22, 3, 36, 2, 37], [26, 4, 43, 1, 44]];
  const ALIGN = [null, [], [6, 18], [6, 22], [6, 26], [6, 30], [6, 34], [6, 22, 38], [6, 24, 42], [6, 26, 46], [6, 28, 50]];
  const bytes = new TextEncoder().encode(text);
  let ver = 1, spec, sizes;
  for (; ver <= 10; ver++) {
    spec = BLOCKS[ver];
    sizes = [];
    for (let g = 1; g < spec.length; g += 2) for (let k = 0; k < spec[g]; k++) sizes.push(spec[g + 1]);
    if (4 + (ver < 10 ? 8 : 16) + 8 * bytes.length <= 8 * sizes.reduce((a, b) => a + b, 0)) break;
  }
  if (ver > 10) return "";
  const capacity = sizes.reduce((a, b) => a + b, 0);

  const bits = [];
  const put = (v, n) => { for (let i = n - 1; i >= 0; i--) bits.push((v >>> i) & 1); };
  put(4, 4);
  put(bytes.length, ver < 10 ? 8 : 16);
  for (const b of bytes) put(b, 8);
  put(0, Math.min(4, capacity * 8 - bits.length));
  while (bits.length % 8) bits.push(0);
  const data = [];
  for (let i = 0; i < bits.length; i += 8) data.push(bits.slice(i, i + 8).reduce((a, b) => (a << 1) | b, 0));
  for (let pad = 0xec; data.length < capacity; pad ^= 0xec ^ 0x11) data.push(pad);

  // Reed-Solomon error correction over GF(256).
  const exp = [], log = [];
  for (let i = 0, x = 1; i < 255; i++) { exp[i] = exp[i + 255] = x; log[x] = i; x = (x << 1) ^ (x & 0x80 ? 0x11d : 0); }
  const mul = (a, b) => (a && b ? exp[log[a] + log[b]] : 0);
  const ecLen = spec[0];
  let gen = [1];
  for (let i = 0; i < ecLen; i++) {
    const next = new Array(gen.length + 1).fill(0);
    gen.forEach((g, j) => { next[j] ^= g; next[j + 1] ^= mul(g, exp[i]); });
    gen = next;
  }
  const dataBlocks = [], ecBlocks = [];
  let at = 0;
  for (const n of sizes) {
    const block = data.slice(at, (at += n));
    const rest = block.concat(new Array(ecLen).fill(0));
    for (let i = 0; i < n; i++) { const c = rest[i]; if (c) for (let j = 1; j < gen.length; j++) rest[i + j] ^= mul(gen[j], c); }
    dataBlocks.push(block);
    ecBlocks.push(rest.slice(n));
  }
  const words = [];
  for (let i = 0; i < Math.max(...sizes); i++) for (const b of dataBlocks) if (i < b.length) words.push(b[i]);
  for (let i = 0; i < ecLen; i++) for (const b of ecBlocks) words.push(b[i]);

  // The fixed patterns, then the data in two-column zigzags from the bottom right.
  const size = 17 + 4 * ver;
  const dark = Array.from({ length: size }, () => new Array(size).fill(false));
  const fixed = Array.from({ length: size }, () => new Array(size).fill(false));
  const set = (r, c, v) => { if (r >= 0 && c >= 0 && r < size && c < size) { dark[r][c] = v; fixed[r][c] = true; } };
  for (const [r0, c0] of [[0, 0], [0, size - 7], [size - 7, 0]])
    for (let r = -1; r <= 7; r++) for (let c = -1; c <= 7; c++)
      set(r0 + r, c0 + c, r >= 0 && r <= 6 && c >= 0 && c <= 6 && (r === 0 || r === 6 || c === 0 || c === 6 || (r >= 2 && r <= 4 && c >= 2 && c <= 4)));
  for (let i = 8; i < size - 8; i++) { set(6, i, i % 2 === 0); set(i, 6, i % 2 === 0); }
  const al = ALIGN[ver];
  for (const r0 of al) for (const c0 of al) {
    if ((r0 === 6 && c0 === 6) || (r0 === 6 && c0 === al[al.length - 1]) || (r0 === al[al.length - 1] && c0 === 6)) continue;
    for (let r = -2; r <= 2; r++) for (let c = -2; c <= 2; c++) set(r0 + r, c0 + c, Math.max(Math.abs(r), Math.abs(c)) !== 1);
  }
  const format = (mask) => {
    let rem = mask; // level M is 00, so the data is the mask alone
    for (let i = 0; i < 10; i++) rem = (rem << 1) ^ ((rem >>> 9) * 0x537);
    const f = ((mask << 10) | rem) ^ 0x5412;
    const bit = (i) => ((f >>> i) & 1) === 1;
    for (let i = 0; i <= 5; i++) set(i, 8, bit(i));
    set(7, 8, bit(6)); set(8, 8, bit(7)); set(8, 7, bit(8));
    for (let i = 9; i < 15; i++) set(8, 14 - i, bit(i));
    for (let i = 0; i < 8; i++) set(8, size - 1 - i, bit(i));
    for (let i = 8; i < 15; i++) set(size - 15 + i, 8, bit(i));
    set(size - 8, 8, true);
  };
  format(0);
  if (ver >= 7) {
    let rem = ver;
    for (let i = 0; i < 12; i++) rem = (rem << 1) ^ ((rem >>> 11) * 0x1f25);
    const v = (ver << 12) | rem;
    for (let i = 0; i < 18; i++) { const b = ((v >>> i) & 1) === 1; set(Math.floor(i / 3), size - 11 + (i % 3), b); set(size - 11 + (i % 3), Math.floor(i / 3), b); }
  }
  let n = 0;
  for (let right = size - 1; right >= 1; right -= 2) {
    if (right === 6) right = 5;
    const up = ((right + 1) & 2) === 0;
    for (let k = 0; k < size; k++) for (let j = 0; j < 2; j++) {
      const r = up ? size - 1 - k : k, c = right - j;
      if (fixed[r][c]) continue;
      dark[r][c] = n < words.length * 8 && ((words[n >>> 3] >>> (7 - (n & 7))) & 1) === 1;
      n++;
    }
  }

  // Each of the eight masks, scored by the standard's penalties; the lowest wins.
  const MASKS = [(r, c) => (r + c) % 2 === 0, (r) => r % 2 === 0, (r, c) => c % 3 === 0, (r, c) => (r + c) % 3 === 0, (r, c) => (Math.floor(r / 2) + Math.floor(c / 3)) % 2 === 0, (r, c) => ((r * c) % 2) + ((r * c) % 3) === 0, (r, c) => (((r * c) % 2) + ((r * c) % 3)) % 2 === 0, (r, c) => (((r + c) % 2) + ((r * c) % 3)) % 2 === 0];
  const apply = (m) => { for (let r = 0; r < size; r++) for (let c = 0; c < size; c++) if (!fixed[r][c] && MASKS[m](r, c)) dark[r][c] = !dark[r][c]; };
  const score = () => {
    let s = 0, count = 0;
    const lines = [];
    for (let i = 0; i < size; i++) { lines.push(dark[i]); lines.push(dark.map((row) => row[i])); }
    for (const line of lines) {
      let run = 1;
      for (let i = 1; i <= size; i++) {
        if (i < size && line[i] === line[i - 1]) { run++; continue; }
        if (run >= 5) s += run - 2;
        run = 1;
      }
      const t = line.map((v) => (v ? "1" : "0")).join("");
      for (const p of ["10111010000", "00001011101"]) for (let i = t.indexOf(p); i >= 0; i = t.indexOf(p, i + 1)) s += 40;
    }
    for (let r = 0; r < size; r++) for (let c = 0; c < size; c++) {
      if (dark[r][c]) count++;
      if (r < size - 1 && c < size - 1 && dark[r][c] === dark[r + 1][c] && dark[r][c] === dark[r][c + 1] && dark[r][c] === dark[r + 1][c + 1]) s += 3;
    }
    return s + 10 * Math.floor(Math.abs((count * 100) / (size * size) - 50) / 5);
  };
  let best = 0, bestScore = Infinity;
  for (let m = 0; m < 8; m++) {
    apply(m); format(m);
    const s = score();
    if (s < bestScore) { best = m; bestScore = s; }
    apply(m);
  }
  apply(best); format(best);

  let path = "";
  for (let r = 0; r < size; r++) for (let c = 0; c < size; c++) if (dark[r][c]) path += "M" + c + " " + r + "h1v1h-1z";
  return '<svg class="qr" viewBox="-4 -4 ' + (size + 8) + " " + (size + 8) + '" shape-rendering="crispEdges" role="img" aria-label="QR code for the link"><path fill="#000" d="' + path + '"/></svg>';
}
