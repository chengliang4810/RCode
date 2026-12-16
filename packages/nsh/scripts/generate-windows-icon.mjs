import { readFile, writeFile } from 'node:fs/promises';
import assert from 'node:assert/strict';
import sharp from 'sharp';

const mark = new URL('../assets/brand/gcode-gc-mark-black.svg', import.meta.url);
const svg = await readFile(mark, 'utf8');
const white = svg.replace('stroke="#000000"', 'stroke="#ffffff"');
assert.notEqual(white, svg);

// The shell uses a static icon on both light and dark surfaces. A narrow
// light keyline protects the dark stroke without adding a background tile.
const sizes = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256];
const directory = Buffer.alloc(6 + 16 * sizes.length);
directory.writeUInt16LE(1, 2);
directory.writeUInt16LE(sizes.length, 4);
const images = [];
let offset = directory.length;
for (const [i, size] of sizes.entries()) {
  const edge = Math.min(3, Math.max(1.6, 82 / size));
  const outline = white.slice(white.indexOf('<path'), white.indexOf('</svg>'))
    .replace('stroke-width="8.5"', 'stroke-width="' + (8.5 + 2 * edge) + '"');
  const source = svg.replace('<path', outline + '<path');
  const png = await sharp(Buffer.from(source), { density: 576 }).resize(size).png().toBuffer();
  const pixels = await sharp(png).ensureAlpha().raw().toBuffer();
  // All corners and the interior of the C must remain clear, even at 16px.
  for (const [x, y] of [[0, 0], [size-1, 0], [0, size-1], [size-1, size-1]]) {
    assert.ok(pixels[4 * (size * y + x) + 3] < 20, 'Opaque background at ' + size);
  }
  const interior = [];
  for (let y = Math.floor(size * .37); y <= size * .63; y++) {
    for (let x = Math.floor(size * .39); x < size * .55; x++) interior.push(pixels[4 * (size * y + x) + 3]);
  }
  assert.ok(Math.min(...interior) < 64, 'Closed C at ' + size);
  const pos = 6 + 16 * i;
  directory[pos] = directory[pos + 1] = size === 256 ? 0 : size;
  directory.writeUInt16LE(1, pos + 4);
  directory.writeUInt16LE(32, pos + 6);
  directory.writeUInt32LE(png.length, pos + 8);
  directory.writeUInt32LE(offset, pos + 12);
  images.push(png);
  offset += png.length;
}

const output = [
  [new URL('gcode-gc-mark-white.svg', mark), Buffer.from(white)],
  [new URL('./windows-installer.ico', import.meta.url), Buffer.concat([directory, ...images])],
];
for (const [file, bytes] of output) {
  if (process.argv.includes('--check')) assert.ok(bytes.equals(await readFile(file)), 'Regenerate ' + file.pathname);
  else await writeFile(file, bytes);
}
