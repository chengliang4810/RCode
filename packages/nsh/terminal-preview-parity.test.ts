import { expect, it } from 'vitest';
import { extractTerminalPreviewUrl, extractTerminalActionURL } from './terminal-preview';

it('extracts local server addresses from ANSI, Python and port output', () => {
  const expected = [null, null, 'http://localhost:3000/path', 'http://127.0.0.1:5173/', 'http://127.0.0.1:8000/',
    'http://127.0.0.1:4000/', 'http://localhost:4000/', 'https://localhost:8000/', 'http://localhost:65536/', 'http://localhost:3000/path'];
  const inputs = ['', 'ordinary http://localhost:3000', 'ready http://localhost:3000/path', '\x1b[32m➜ Local: http://0.0.0.0:5173/\x1b[0m', 'Serving HTTP on :: port 8000',
    'server http://[::1]:4000/', 'available http://localhost:80/ and http://localhost:4000/', 'running https://localhost:443/ and https://localhost:8000/', 'vite http://localhost:65536/', 'ready (http://localhost:3000/path).'];
  expect(inputs.map(extractTerminalPreviewUrl)).toEqual(expected);
});
it('selects a project action URL by port, host and path priority', () => {
  const inputs = ['', 'Visit https://example.invalid/docs.', 'https://remote.invalid:4000/path and http://localhost:3000/', '\x1b[32mhttp://localhost:3000/deep/path?q=x http://localhost:4000/\x1b[0m', 'http://localhost:80/ https://remote.invalid:4000/path', 'http://[::1]:5000/'];
  expect(inputs.map(extractTerminalActionURL)).toEqual([null, 'https://example.invalid/docs', 'http://localhost:3000',
    'http://localhost:4000', 'https://remote.invalid:4000', 'http://[::1]:5000']);

});
