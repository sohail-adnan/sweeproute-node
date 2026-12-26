/* SweepRoute zero-dependency ISO/IEC 18004 QR Code encoder (Byte mode, EC Level M, V1-V9).
 * Renders onto a <canvas> with strict CSP compatibility (zero eval, zero unsafe DOM sinks, zero network).
 */
(function (root) {
  "use strict";

  // Version table for EC Level M: [version, size, totalData, alignCenters, blockSpec]
  // blockSpec = [[count, dataPerBlock, ecPerBlock], ...]
  const SPECS = [
    [1, 21, 16, [], [[1, 16, 10]]],
    [2, 25, 28, [6, 18], [[1, 28, 16]]],
    [3, 29, 44, [6, 22], [[1, 44, 26]]],
    [4, 33, 64, [6, 26], [[2, 32, 18]]],
    [5, 37, 86, [6, 30], [[2, 43, 24]]],
    [6, 41, 108, [6, 34], [[4, 27, 16]]],
    [7, 45, 124, [6, 22, 38], [[4, 31, 18]]],
    [8, 49, 154, [6, 24, 42], [[2, 38, 22], [2, 39, 22]]],
    [9, 53, 182, [6, 26, 46], [[3, 36, 22], [2, 37, 22]]],
  ];

  // GF(256) with primitive polynomial 0x11d
  const EXP = new Uint8Array(512);
  const LOG = new Uint8Array(256);
  let x = 1;
  for (let i = 0; i < 255; i++) {
    EXP[i] = x;
    LOG[x] = i;
    x <<= 1;
    if (x & 0x100) x ^= 0x11d;
  }
  for (let i = 255; i < 512; i++) EXP[i] = EXP[i - 255];

  function gfMul(a, b) {
    return a === 0 || b === 0 ? 0 : EXP[LOG[a] + LOG[b]];
  }

  function polyMul(p, q) {
    const out = new Uint8Array(p.length + q.length - 1);
    for (let i = 0; i < p.length; i++) {
      for (let j = 0; j < q.length; j++) out[i + j] ^= gfMul(p[i], q[j]);
    }
    return out;
  }

  function rsGenerator(degree) {
    let g = new Uint8Array([1]);
    for (let i = 0; i < degree; i++) {
      g = polyMul(g, new Uint8Array([1, EXP[i]]));
    }
    return g;
  }

  function rsEncode(data, ecLen) {
    const gen = rsGenerator(ecLen);
    const buf = new Uint8Array(data.length + ecLen);
    buf.set(data, 0);
    for (let i = 0; i < data.length; i++) {
      const factor = buf[i];
      if (factor !== 0) {
        for (let j = 0; j < gen.length; j++) buf[i + j] ^= gfMul(gen[j], factor);
      }
    }
    return buf.slice(data.length);
  }

  function bchBits(val, dataBits, totalBits, poly) {
    let v = val << (totalBits - dataBits);
    const polyDeg = totalBits - dataBits;
    for (let i = dataBits - 1; i >= 0; i--) {
      if ((v >>> (i + polyDeg)) & 1) v ^= poly << i;
    }
    return (val << polyDeg) | v;
  }

  function utf8Bytes(str) {
    return new TextEncoder().encode(String(str));
  }

  function chooseSpec(byteLen) {
    for (const s of SPECS) {
      if (byteLen <= s[2] - 2) return s; // 4-bit mode + 8-bit count for V1-V9
    }
    throw new Error("QR payload too long (max 180 bytes)");
  }

  function buildCodewords(bytes, spec) {
    const totalData = spec[2];
    const bits = [];
    const pushBits = (val, n) => {
      for (let i = n - 1; i >= 0; i--) bits.push((val >>> i) & 1);
    };
    pushBits(0b0100, 4); // Byte mode
    pushBits(bytes.length, 8);
    for (const b of bytes) pushBits(b, 8);
    const maxBits = totalData * 8;
    const term = Math.min(4, maxBits - bits.length);
    for (let i = 0; i < term; i++) bits.push(0);
    while (bits.length % 8 !== 0) bits.push(0);

    const data = new Uint8Array(totalData);
    for (let i = 0; i < bits.length / 8; i++) {
      let v = 0;
      for (let j = 0; j < 8; j++) v = (v << 1) | bits[i * 8 + j];
      data[i] = v;
    }
    let idx = bits.length / 8;
    let pad = 0xec;
    while (idx < totalData) {
      data[idx++] = pad;
      pad = pad === 0xec ? 0x11 : 0xec;
    }

    const blocks = [];
    let offset = 0;
    for (const [count, dLen, eLen] of spec[4]) {
      for (let k = 0; k < count; k++) {
        const d = data.slice(offset, offset + dLen);
        offset += dLen;
        blocks.push({ d, e: rsEncode(d, eLen) });
      }
    }

    const out = [];
    const maxD = Math.max(...blocks.map((b) => b.d.length));
    for (let i = 0; i < maxD; i++) {
      for (const b of blocks) if (i < b.d.length) out.push(b.d[i]);
    }
    const maxE = Math.max(...blocks.map((b) => b.e.length));
    for (let i = 0; i < maxE; i++) {
      for (const b of blocks) if (i < b.e.length) out.push(b.e[i]);
    }
    return new Uint8Array(out);
  }

  function makeMatrix(size) {
    return Array.from({ length: size }, () => new Int8Array(size).fill(-1));
  }

  function drawFinder(m, r0, c0) {
    const n = m.length;
    for (let r = -1; r <= 7; r++) {
      for (let c = -1; c <= 7; c++) {
        const rr = r0 + r;
        const cc = c0 + c;
        if (rr < 0 || cc < 0 || rr >= n || cc >= n) continue;
        const inside = r >= 0 && r <= 6 && c >= 0 && c <= 6;
        const dark =
          inside &&
          (r === 0 || r === 6 || c === 0 || c === 6 || (r >= 2 && r <= 4 && c >= 2 && c <= 4));
        m[rr][cc] = dark ? 1 : 0;
      }
    }
  }

  function drawAlignment(m, r0, c0) {
    for (let r = -2; r <= 2; r++) {
      for (let c = -2; c <= 2; c++) {
        const dark = Math.max(Math.abs(r), Math.abs(c)) !== 1;
        m[r0 + r][c0 + c] = dark ? 1 : 0;
      }
    }
  }

  function reserveFunctionModules(spec) {
    const [ver, size, , centers] = spec;
    const m = makeMatrix(size);
    drawFinder(m, 0, 0);
    drawFinder(m, 0, size - 7);
    drawFinder(m, size - 7, 0);

    for (let i = 8; i < size - 8; i++) {
      if (m[6][i] === -1) m[6][i] = i % 2 === 0 ? 1 : 0;
      if (m[i][6] === -1) m[i][6] = i % 2 === 0 ? 1 : 0;
    }

    for (const r of centers) {
      for (const c of centers) {
        const overlapsFinder =
          (r <= 8 && c <= 8) ||
          (r <= 8 && c >= size - 8) ||
          (r >= size - 8 && c <= 8);
        if (overlapsFinder) continue;
        drawAlignment(m, r, c);
      }
    }

    // Dark module
    m[4 * ver + 9][8] = 1;

    // Reserve format info (placeholder 0)
    for (let i = 0; i < 9; i++) {
      if (m[8][i] === -1) m[8][i] = 0;
      if (m[i][8] === -1) m[i][8] = 0;
    }
    for (let i = 0; i < 8; i++) {
      if (m[8][size - 1 - i] === -1) m[8][size - 1 - i] = 0;
      if (m[size - 1 - i][8] === -1) m[size - 1 - i][8] = 0;
    }

    // Version info for V7+
    if (ver >= 7) {
      const vbits = bchBits(ver, 6, 18, 0x1f25);
      for (let i = 0; i < 18; i++) {
        const bit = (vbits >>> i) & 1;
        const a = size - 11 + (i % 3);
        const b = Math.floor(i / 3);
        m[b][a] = bit;
        m[a][b] = bit;
      }
    }
    return m;
  }

  function applyMaskBit(mask, r, c) {
    switch (mask) {
      case 0: return (r + c) % 2 === 0;
      case 1: return r % 2 === 0;
      case 2: return c % 3 === 0;
      case 3: return (r + c) % 3 === 0;
      case 4: return (Math.floor(r / 2) + Math.floor(c / 3)) % 2 === 0;
      case 5: return ((r * c) % 2) + ((r * c) % 3) === 0;
      case 6: return (((r * c) % 2) + ((r * c) % 3)) % 2 === 0;
      case 7: return (((r + c) % 2) + ((r * c) % 3)) % 2 === 0;
      default: return false;
    }
  }

  function writeFormat(m, mask) {
    const size = m.length;
    // EC level M indicator = 00
    const raw = bchBits((0b00 << 3) | mask, 5, 15, 0x537) ^ 0x5412;
    const bit = (i) => (raw >>> i) & 1;
    // Top-left copy
    for (let i = 0; i <= 5; i++) m[8][i] = bit(14 - i);
    m[8][7] = bit(8);
    m[8][8] = bit(7);
    m[7][8] = bit(6);
    for (let i = 0; i <= 5; i++) m[5 - i][8] = bit(5 - i);
    // Split copy
    for (let i = 0; i <= 6; i++) m[size - 1 - i][8] = bit(14 - i);
    for (let i = 0; i <= 7; i++) m[8][size - 8 + i] = bit(7 - i);
  }

  function buildMaskedMatrix(spec, codewords, mask) {
    const m = reserveFunctionModules(spec);
    const size = spec[1];
    let bitIdx = 0;
    const totalBits = codewords.length * 8;
    let up = true;
    for (let col = size - 1; col >= 1; col -= 2) {
      if (col === 6) col--;
      for (let i = 0; i < size; i++) {
        const r = up ? size - 1 - i : i;
        for (let dx = 0; dx < 2; dx++) {
          const c = col - dx;
          if (m[r][c] !== -1) continue;
          let dark = 0;
          if (bitIdx < totalBits) {
            dark = (codewords[bitIdx >>> 3] >>> (7 - (bitIdx & 7))) & 1;
            bitIdx++;
          }
          if (applyMaskBit(mask, r, c)) dark ^= 1;
          m[r][c] = dark;
        }
      }
      up = !up;
    }
    writeFormat(m, mask);
    return m;
  }

  function penaltyScore(m) {
    const n = m.length;
    let score = 0;
    // Rule 1: runs of >= 5
    for (let r = 0; r < n; r++) {
      let run = 1;
      for (let c = 1; c < n; c++) {
        if (m[r][c] === m[r][c - 1]) run++;
        else { if (run >= 5) score += 3 + (run - 5); run = 1; }
      }
      if (run >= 5) score += 3 + (run - 5);
    }
    for (let c = 0; c < n; c++) {
      let run = 1;
      for (let r = 1; r < n; r++) {
        if (m[r][c] === m[r - 1][c]) run++;
        else { if (run >= 5) score += 3 + (run - 5); run = 1; }
      }
      if (run >= 5) score += 3 + (run - 5);
    }
    // Rule 2: 2x2 blocks
    for (let r = 0; r < n - 1; r++) {
      for (let c = 0; c < n - 1; c++) {
        const v = m[r][c];
        if (v === m[r][c + 1] && v === m[r + 1][c] && v === m[r + 1][c + 1]) score += 3;
      }
    }
    // Rule 4: dark ratio
    let dark = 0;
    for (let r = 0; r < n; r++) for (let c = 0; c < n; c++) if (m[r][c] === 1) dark++;
    const pct = Math.abs((dark * 100) / (n * n) - 50);
    score += Math.floor(pct / 5) * 10;
    return score;
  }

  function encodeQR(text) {
    const bytes = utf8Bytes(text);
    const spec = chooseSpec(bytes.length);
    const cw = buildCodewords(bytes, spec);
    let best = null;
    let bestScore = Infinity;
    for (let mask = 0; mask < 8; mask++) {
      const m = buildMaskedMatrix(spec, cw, mask);
      const sc = penaltyScore(m);
      if (sc < bestScore) { bestScore = sc; best = m; }
    }
    return best;
  }

  function renderQRToCanvas(canvas, text, sizePx) {
    const m = encodeQR(text);
    const quiet = 4;
    const modules = m.length + quiet * 2;
    const scale = Math.max(2, Math.floor((sizePx || 220) / modules));
    const dim = modules * scale;
    canvas.width = dim;
    canvas.height = dim;
    const ctx = canvas.getContext("2d");
    ctx.fillStyle = "#ffffff";
    ctx.fillRect(0, 0, dim, dim);
    ctx.fillStyle = "#0b0f17";
    for (let r = 0; r < m.length; r++) {
      for (let c = 0; c < m.length; c++) {
        if (m[r][c] === 1) {
          ctx.fillRect((c + quiet) * scale, (r + quiet) * scale, scale, scale);
        }
      }
    }
  }

  const api = { encodeQR, renderQRToCanvas };
  if (typeof module !== "undefined" && module.exports) module.exports = api;
  else root.SweepRouteQR = api;
})(typeof window !== "undefined" ? window : globalThis);
