import { polygonPath } from './shared/lib/assistant-avatar/vendor/grok-anatomy/player.js';
import { expect, it } from 'vitest';
import { assistantAvatarArtboard, assistantAvatarSvg, createAssistantAvatarPlayer } from './shared/lib/assistant-avatar/engine';
import { AVATAR_SHAPES, encodeAssistantAvatar, resolveAssistantAvatar } from './shared/lib/assistant-avatar/recipe';
import { createInteractiveAssistantFrames, createNativeAssistantFrames, workingAvatarModelSvg } from './assistants-avatar-frame';

it('renders the built-in assistant with the round blue picker avatar until customized', () => {
  const recipe = resolveAssistantAvatar('builtin_assistant');
  expect(recipe).toMatchObject({ shape: 'round', eyes: 'capsule', color: 'blue' });
  expect(assistantAvatarSvg('builtin_assistant')).toContain('#4b8fe8');
  const custom = encodeAssistantAvatar({ ...recipe, shape: 'heart', color: 'rose' });
  expect(resolveAssistantAvatar(custom)).toMatchObject({ shape: 'heart', color: 'rose' });
});

it.each(AVATAR_SHAPES)('native working %s uses the exact reference paths, pigments, cutouts and whole-scene fit', shape => {
  for (const color of ['mint', 'graphite'] as const) {
    const recipe = { ...resolveAssistantAvatar('native-test'), shape, color };
    const seed = encodeAssistantAvatar(recipe), board = assistantAvatarArtboard(recipe);
    const native = createNativeAssistantFrames(seed), player = createAssistantAvatarPlayer(recipe, seed, 'working', true);
    for (const dt of [0, 1 / 30, 0.1, 0.1]) {
      const { model, bounds, hoverScale } = player.advance(dt);
      const actual = decodeURIComponent(native.sample(dt).split(',').slice(1).join(','));
      const extent = Math.max(board.cx - bounds.x0, bounds.x1 - board.cx, board.cy - bounds.y0, bounds.y1 - board.cy);
      const limit = board.size / 2 * 0.98 / Math.max(extent, 1e-6);
      const scale = Math.min(1, limit, limit / hoverScale) * hoverScale;
      expect(actual).toContain(`viewBox="${board.viewBox}"`);
      expect(actual).toContain(`<g transform="translate(${board.cx} ${board.cy}) scale(${scale}) translate(${-board.cx} ${-board.cy})">`);
      const body = model.mode === 'sphere' ? model.bodyD : polygonPath(model.bodyPts);
      const eyes = model.mode === 'sphere' ? model.eyesD : model.eyesPts.map(polygonPath).join('');
      expect(actual).toContain(`<path d="${body}" fill="${model.inkPaint}" fill-rule="evenodd"`);
      if (!eyes) {
        expect(actual.match(/<path /g)).toHaveLength(1);
      } else if (model.mode === 'morph' && model.cutout) {
        expect(actual).toContain(`<path d="${eyes}" fill="black"/></mask>`);
        expect(actual).toContain('mask="url(#native-avatar-holes)"');
      } else {
        expect(actual).toContain(`<path d="${eyes}" fill="${model.spotPaint}"`);
        if (model.mode === 'morph') expect(actual).toContain('clip-path="url(#native-avatar-body)"');
      }
    }
    expect(native.still()).toBe('data:image/svg+xml,' + encodeURIComponent(assistantAvatarSvg(seed)));
  }
});
it('refuses an expanded future model instead of fabricating a compact lookalike', () => {
  const player = createAssistantAvatarPlayer({ ...resolveAssistantAvatar('x'), shape: 'square' }, 'x', 'working', true);
  const model = player.advance(0).model;
  if (model.mode !== 'morph') throw new Error('expected reference compact model');
  expect(() => workingAvatarModelSvg({ ...model, zoom: 2 }, '0 0 256 256', '')).toThrow('unsupported_native_working_avatar_model');
});

it.each(AVATAR_SHAPES)('interactive %s supports hover, blink, and pointer gaze without throwing and settles cleanly to idle', shape => {
  const recipe = { ...resolveAssistantAvatar('desktop-interactive'), shape, color: 'mint' as const };
  const seed = encodeAssistantAvatar(recipe);
  const interactive = createInteractiveAssistantFrames(seed);

  const rest = interactive.sample(0);
  expect(rest.uri.startsWith('data:image/svg+xml,')).toBe(true);
  expect(decodeURIComponent(rest.uri.split(',').slice(1).join(','))).toContain('<svg ');
  expect(rest.hovering).toBe(false);
  expect(rest.blinking).toBe(false);
  expect(rest.settled).toBe(true);
  expect(interactive.still()).toBe('data:image/svg+xml,' + encodeURIComponent(assistantAvatarSvg(seed)));

  // Hover reaction plays and settles cleanly.
  interactive.hover();
  const hoverMid = interactive.sample(0.15);
  expect(hoverMid.hovering).toBe(true);
  expect(hoverMid.uri).not.toBe(rest.uri);
  expect(hoverMid.uri.startsWith('data:image/svg+xml,')).toBe(true);
  let hoverEnd = hoverMid;
  for (let i = 0; i < 30; i++) hoverEnd = interactive.sample(1 / 30);
  expect(hoverEnd.hovering).toBe(false);
  expect(hoverEnd.blinking).toBe(false);
  expect(hoverEnd.settled).toBe(true);

  // Blink reaction plays and settles cleanly.
  interactive.blink();
  const blinkMid = interactive.sample(0.08);
  expect(blinkMid.blinking).toBe(true);
  expect(blinkMid.uri.startsWith('data:image/svg+xml,')).toBe(true);
  let blinkEnd = blinkMid;
  for (let i = 0; i < 30; i++) blinkEnd = interactive.sample(1 / 30);
  expect(blinkEnd.blinking).toBe(false);
  expect(blinkEnd.hovering).toBe(false);
  expect(blinkEnd.settled).toBe(true);

  // Pointer gaze shifts the pose away from rest, then eases back to settled rest when cleared.
  interactive.setGaze([0.6, -0.3]);
  let gazed = interactive.sample(1 / 30);
  for (let i = 0; i < 20; i++) gazed = interactive.sample(1 / 30);
  expect(gazed.uri.startsWith('data:image/svg+xml,')).toBe(true);
  expect(gazed.uri).not.toBe(rest.uri);
  expect(gazed.hovering).toBe(false);
  expect(gazed.blinking).toBe(false);

  interactive.setGaze(null);
  let gazeReset = interactive.sample(1 / 30);
  for (let i = 0; i < 45; i++) gazeReset = interactive.sample(1 / 30);
  expect(gazeReset.settled).toBe(true);
  expect(gazeReset.hovering).toBe(false);
  expect(gazeReset.blinking).toBe(false);
});
