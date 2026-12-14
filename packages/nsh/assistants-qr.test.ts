import { createHash } from 'node:crypto';
import { expect, it } from 'vitest';
import { assistantQRMatrix, drawPairingQrModules, pairingQrEdges } from './assistants-qr';

it.each([
  ['https://example.invalid/pair?code=opaque-test', 29, 'a654771dd7f247ddeb87ab575f9c2275da3035a3a190f5b2aca0d9992f587e48'],
  ['a'.repeat(271), 57, '937d36ccbe54a7d61fccd11773797aeb8b7cce42bf737133ea35f91f6d1cd75a'],
  ['中文🟢 test', 21, 'a9c76250b8c27aa5453443e1f6514553c53baab73ff1a0ff5bd5ab97d9ab81c8'],
  ['b'.repeat(1000), 105, '11cd21493bae0da224273b88366afe67f1f5c9b37daf767bc97bfd37606c6c02'],
  ['c'.repeat(2953), 177, '27a7f95c0455cb45a8d661920a9aea011c690c0755d9dcaa269e7af89c4332eb'],
] as const)('matches qrcode 1.5.4 byte-mode L mask 0 matrix %#', (value, size, digest) => {
  const matrix = assistantQRMatrix(value);
  expect(matrix.length).toBe(size);
  expect(matrix.every(row => row.length === size)).toBe(true);
  expect(createHash('sha256').update(Uint8Array.from(matrix.flat(), Number)).digest('hex')).toBe(digest);
});
it('rejects empty/oversized inputs for device pairing', () => {
  expect(() => assistantQRMatrix('')).toThrow('qr_capacity');
  expect(() => assistantQRMatrix('a'.repeat(2954))).toThrow('qr_capacity');
});

it.each([1, 1.25, 1.5, 1.75, 2, 2.25, 2.5, 3])('preserves the pairing matrix on physical pixels at scale %d', scale => {
  for (const [size, padding] of [[236, 16], [162, 12]] as const) {
    for (const bytes of [23, 280, 402, 500]) {
      const grid = assistantQRMatrix('a'.repeat(bytes));
      const pixels = Math.round(size * scale);
      const edges = pairingQrEdges(grid.length, size, padding, scale);
      const boundaries = edges.map(x => Math.round(x * scale));
      const start = boundaries[0]!, end = boundaries[grid.length]!;
      expect(Math.min(start, pixels - end)).toBeGreaterThanOrEqual(4 * (end - start) / grid.length);
      expect(boundaries.every((x, i) => Math.abs(x - edges[i]! * scale) < 1e-8 && (!i || x > boundaries[i - 1]!))).toBe(true);
      const raster = new Uint8Array(pixels * pixels);
      drawPairingQrModules(grid, edges, (x, y, w, h) => {
        const left = Math.round(x * scale), right = Math.round((x + w) * scale);
        for (let row = Math.round(y * scale); row < Math.round((y + h) * scale); row++) {
          raster.fill(1, row * pixels + left, row * pixels + right);
        }
      });
      const expected = new Uint8Array(pixels * pixels);
      grid.forEach((row, r) => row.forEach((dark, c) => {
        if (!dark) return;
        for (let y = boundaries[r]!; y < boundaries[r + 1]!; y++) {
          expected.fill(1, y * pixels + boundaries[c]!, y * pixels + boundaries[c + 1]!);
        }
      }));
      expect(Buffer.compare(raster, expected)).toBe(0);
      if (bytes === 402 && size === 236 && scale === 2) {
        expect(grid.length).toBe(69);
        expect(end - start).toBe(69 * 6);
      }
    }
  }
});
