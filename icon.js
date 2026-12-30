// App/drag icon: dark rounded tile with a blue waveform, as raw premultiplied BGRA pixels (no asset files).
// node icon.js -> writes build/icon.png (256px, for the exe/installer)
function drawIcon(S, windowsIcon = false) {
  const k = S / 48, R = 9 * k, buf = Buffer.alloc(S * S * 4);
  const compact = windowsIcon && S < 40;
  const bars = compact && S === 16 ? [10, 20, 14, 32, 22, 26, 10]
    : compact && S === 20 ? [8, 16, 24, 16, 32, 20, 26, 14, 8]
    : compact && S === 24 ? [8, 14, 24, 18, 32, 24, 16, 26, 12, 18, 8]
    : [8, 14, 22, 28, 20, 32, 24, 16, 26, 12, 18, 10, 6];
  const step = compact ? 2 : 3 * k, bw = compact ? 1 : 2 * k;
  const left = (S - bars.length * step + (step - bw)) / 2;
  const x0 = compact ? Math.floor(left) : left;
  for (let y = 0; y < S; y++) for (let x = 0; x < S; x++) {
    const dx = Math.max(R - x, 0, x - (S - 1 - R)), dy = Math.max(R - y, 0, y - (S - 1 - R));
    const d = Math.hypot(dx, dy);
    if (d > R) continue;
    const a = Math.round(255 * Math.min(1, R + 0.5 - d));
    const edge = d > R - 1.2 * k || x < k || y < k || x >= S - k || y >= S - k;
    let [b, g, r] = edge ? [0x40, 0x40, 0x40] : [0x23, 0x23, 0x23];
    const i = Math.floor((x - x0) / step);
    if (x >= x0 && i < bars.length && (x - x0) - i * step < bw && Math.abs(y - S / 2 + 0.5) <= bars[i] * k / 2) [b, g, r] = [0xeb, 0x8c, 0x2d];
    const p = (y * S + x) * 4;
    buf[p] = b * a / 255; buf[p + 1] = g * a / 255; buf[p + 2] = r * a / 255; buf[p + 3] = a;
  }
  return buf;
}

// Minimal PNG encoder (RGBA, straight alpha) via zlib.
function toPng(bgra, S) {
  const zlib = require('zlib');
  const raw = Buffer.alloc((S * 4 + 1) * S);
  for (let y = 0; y < S; y++) for (let x = 0; x < S; x++) {
    const s = (y * S + x) * 4, o = y * (S * 4 + 1) + 1 + x * 4, a = bgra[s + 3];
    const un = v => a ? Math.min(255, Math.round(v * 255 / a)) : 0;
    raw[o] = un(bgra[s + 2]); raw[o + 1] = un(bgra[s + 1]); raw[o + 2] = un(bgra[s]); raw[o + 3] = a;
  }
  const crcT = Array.from({ length: 256 }, (_, n) => { let c = n; for (let k = 0; k < 8; k++) c = c & 1 ? 0xEDB88320 ^ (c >>> 1) : c >>> 1; return c >>> 0; });
  const crc = b => { let c = 0xFFFFFFFF; for (const x of b) c = crcT[(c ^ x) & 255] ^ (c >>> 8); return (c ^ 0xFFFFFFFF) >>> 0; };
  const chunk = (t, d) => { const l = Buffer.alloc(4); l.writeUInt32BE(d.length); const td = Buffer.concat([Buffer.from(t), d]); const c = Buffer.alloc(4); c.writeUInt32BE(crc(td)); return Buffer.concat([l, td, c]); };
  const ih = Buffer.alloc(13); ih.writeUInt32BE(S, 0); ih.writeUInt32BE(S, 4); ih[8] = 8; ih[9] = 6;
  return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk('IHDR', ih), chunk('IDAT', zlib.deflateSync(raw)), chunk('IEND', Buffer.alloc(0))]);
}

module.exports = { drawIcon };
if (require.main === module) {
  const fs = require('fs'), path = require('path');
  fs.mkdirSync(path.join(__dirname, 'build'), { recursive: true });
  const png = toPng(drawIcon(256), 256);
  fs.writeFileSync(path.join(__dirname, 'build', 'icon.png'), png);
  // Keep the waveform legible in a 16px caption at common Windows DPI scales.
  const winSizes = [16, 20, 24, 32, 40, 48, 64, 128, 256];
  const ico = Buffer.alloc(6 + 16 * winSizes.length);
  ico.writeUInt16LE(1, 2); ico.writeUInt16LE(winSizes.length, 4);
  let offset = ico.length;
  const frames = winSizes.map((size, index) => {
    const data = size === 256 ? png : toPng(drawIcon(size, true), size);
    const p = 6 + 16 * index;
    ico[p] = ico[p+1] = size === 256 ? 0 : size;
    ico.writeUInt16LE(1, p+4); ico.writeUInt16LE(32, p+6);
    ico.writeUInt32LE(data.length, p+8); ico.writeUInt32LE(offset, p+12);
    offset += data.length;
    return data;
  });
  fs.writeFileSync(path.join(__dirname, 'build', 'icon.ico'), Buffer.concat([ico, ...frames]));
  // ICNS supports PNG images at multiple resolutions, including the Retina sizes.
  const record = (type, data) => {
    const header = Buffer.alloc(8);
    header.write(type); header.writeUInt32BE(8 + data.length, 4);
    return Buffer.concat([header, data]);
  };
  const sizes = { icp4: 16, icp5: 32, icp6: 64, ic07: 128, ic08: 256, ic09: 512, ic10: 1024 };
  const images = Object.entries(sizes).map(([type, size]) => record(type, toPng(drawIcon(size), size)));
  fs.writeFileSync(path.join(__dirname, 'build', 'icon-mac.icns'), record('icns', Buffer.concat(images)));
  console.log('build/icon.png, build/icon-mac.icns');
}
