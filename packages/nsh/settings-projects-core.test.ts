import { describe, expect, it } from 'vitest';
import { projectIconMime, projectIconResult, resolveProjectAccentColor, settingsProjectColors, settingsProjectPatch } from './settings-projects-core';
import { projectsFrom } from './model';
import { settingsMutation, settingsSkillReadOnly, settingsProviderModelsPatch } from './settings-protocol';

describe('native project settings mutation', () => {
  const selected = { id: 'a', path: '/fixture/a', label: 'Old', iconImage: { updatedAt: 1 }, defaultModel: 'p/m', extension: { enabled: true } };
  const unrelated = { id: 'b', path: '/fixture/b', label: 'Other', order: 7 };
  const snapshot = { projects: [selected, unrelated], activeProjectId: 'b', privateHostSetting: true };
  it('patches allowed fields into the fresh collection without serializing unrelated settings', () => {
    const result = settingsProjectPatch(snapshot, 'a', { label: ' New ', icon: 'code', color: 'keyword', iconBackground: ' #ABC ', defaultModel: 'p/m', activeProjectId: 'a', path: '/wrong', extension: null });
    expect(Object.keys(result)).toEqual(['projects']);
    expect(result.projects[0]).toEqual({ ...selected, label: 'New', icon: 'code', color: 'keyword', iconBackground: '#abc' });
    expect(result.projects[1]).toBe(unrelated);
    expect(snapshot.projects[0]).toBe(selected);
  });
  it('clears an inherited default without dropping custom image metadata', () => {
    const result = settingsProjectPatch(snapshot, 'a', { defaultModel: null, icon: null, color: null, iconBackground: null });
    expect(result.projects[0]).toEqual({ id: 'a', path: '/fixture/a', label: 'Old', iconImage: { updatedAt: 1 }, extension: { enabled: true }, icon: null, color: null, iconBackground: null });
  });
  it('clears custom image metadata only when iconImage: null is explicitly requested', () => {
    const result = settingsProjectPatch(snapshot, 'a', { icon: 'rocket', iconImage: null });
    expect(result.projects[0]).toEqual({ id: 'a', path: '/fixture/a', label: 'Old', defaultModel: 'p/m', extension: { enabled: true }, icon: 'rocket', iconImage: null });
    expect(() => settingsProjectPatch(snapshot, 'a', { iconImage: { updatedAt: 2 } })).toThrow('Invalid project icon image');
  });
  it('resolves project accent colors from active theme colors and readable fallbacks', () => {
    const themeColors = {
      syntax: {
        base: { keyword: '#aa11bb', string: '#11bb66', number: '#ee9900', type: '#2266dd', comment: '#777777' },
        tokens: { constant: '#ff6622' },
      },
      status: { error: '#dd2222', success: '#22aa44' },
      primary: { base: '#ffaa00' },
    } as Parameters<typeof resolveProjectAccentColor>[1];
    expect(resolveProjectAccentColor('keyword', themeColors)).toBe('#aa11bb');
    expect(resolveProjectAccentColor('constant', themeColors)).toBe('#ff6622');
    expect(resolveProjectAccentColor('primary', themeColors)).toBe('#ffaa00');
    expect(resolveProjectAccentColor('error', themeColors)).toBe('#dd2222');
    expect(resolveProjectAccentColor(null, themeColors, { mutedForeground: '#999' })).toBe('#999');
    for (const key of settingsProjectColors) {
      expect(resolveProjectAccentColor(key, undefined, { dark: true })).toMatch(/^#/);
      expect(resolveProjectAccentColor(key, undefined, { dark: false })).toMatch(/^#/);
    }
  });
  it('validates supported project icon MIME types and file extensions', () => {
    expect(projectIconMime('image/png', 'logo.bin')).toBe('image/png');
    expect(projectIconMime('', 'logo.JPG')).toBe('image/jpeg');
    expect(projectIconMime('', 'logo.svg')).toBe('image/svg+xml');
    expect(projectIconMime('image/svg+xml; charset=utf-8', 'logo')).toBe('image/svg+xml');
    expect(projectIconMime('application/octet-stream', 'logo.PNG')).toBe('image/png');
    expect(projectIconMime('image/gif', 'anim.png')).toBeUndefined();
    expect(projectIconMime('image/gif', 'anim.gif')).toBeUndefined();
    expect(projectIconMime('', 'notes.txt')).toBeUndefined();
  });
  it('applies upload, removal and discovery metadata while preserving unsaved edits and other projects', () => {
    const draft = { ...selected, label: 'Draft', iconBackground: '#abc' };
    const changes = { label: 'Draft', iconBackground: '#abc', iconImage: null };
    const custom = { source: 'custom', mime: 'image/png', updatedAt: 1700000000001 };
    const upload = projectIconResult('upload', { project: { ...selected, iconImage: custom } }, draft, changes);
    expect(upload.draft).toEqual({ ...draft, iconImage: custom });
    expect(upload.changes).toEqual({ label: 'Draft', iconBackground: '#abc' });
    expect(projectsFrom({ projects: [upload.project, unrelated] })[0].iconImage).toEqual({ updatedAt: custom.updatedAt });
    const skipped = projectIconResult('discover', { project: upload.project, skipped: true }, draft, changes);
    expect(skipped.skipped).toBe(true);
    expect(skipped.draft.iconImage).toEqual(custom);
    const removed = projectIconResult('remove', { project: { id: 'a', path: draft.path } }, upload.draft, upload.changes);
    expect(removed.draft).not.toHaveProperty('iconImage');
    expect(removed.draft.iconBackground).toBeNull();
    expect(removed.changes).toEqual({ label: 'Draft' });
    const automatic = { source: 'auto', mime: 'image/x-icon', updatedAt: custom.updatedAt + 1 };
    const found = projectIconResult('discover', { project: { ...selected, iconImage: automatic } }, removed.draft, removed.changes);
    expect(found.draft.iconImage).toEqual(automatic);
    expect(found.draft.label).toBe('Draft');
    expect(changes.iconImage).toBeNull();
    expect(draft.iconImage.updatedAt).toBe(1);
  });
  it('rejects incomplete, mismatched and failed icon responses without clearing the draft', () => {
    const image = { source: 'custom', mime: 'image/jpeg', updatedAt: 25 };
    const draft = { ...selected, iconImage: image };
    for (const project of [null, {}, unrelated, { ...draft, path: '/other' }, { ...draft, iconImage: null },
      { ...draft, iconImage: { ...image, updatedAt: 0 } }, { ...draft, iconImage: { ...image, mime: 'text/plain' } }]) {
      expect(() => projectIconResult('upload', { project }, draft, {})).toThrow();
    }
    expect(() => projectIconResult('discover', { project: draft }, draft, {})).toThrow();
    expect(() => projectIconResult('remove', { project: draft }, draft, {})).toThrow();
    expect(() => projectIconResult('remove', { success: false, project: draft }, draft, {})).toThrow();
    expect(draft.iconImage).toEqual(image);
  });
  it('does not recreate a removed project or convert a malformed collection to empty success', () => {
    expect(() => settingsProjectPatch({ projects: [] }, 'a', { label: 'New' })).toThrow('no longer exists');
    expect(() => settingsProjectPatch({}, 'a', { label: 'New' })).toThrow('Invalid settings collection');
  });
  it.each([{ label: ' ' }, { icon: 'unknown' }, { color: '#ffffff' }, { iconBackground: 'red' }, { defaultModel: 'model-only' }])('rejects invalid metadata without mutating the snapshot: %j', changes => {
    expect(() => settingsProjectPatch(snapshot, 'a', changes)).toThrow();
    expect(snapshot.projects).toEqual([selected, unrelated]);
  });
});

describe('native built-in skill write guard', () => {
  it('recognizes both collection and detail identities and refuses constructing a write', () => {
    expect(settingsSkillReadOnly({ path: '<built-in>' })).toBe(true);
    expect(settingsSkillReadOnly({ targetPath: '<built-in>' })).toBe(true);
    expect(settingsSkillReadOnly({ path: '/fixture/SKILL.md' })).toBe(false);
    expect(() => settingsMutation('skills.installed', 'builtin', { targetPath: '<built-in>', instructions: 'write' }, false)).toThrow('read-only');
  });
});

describe('native Provider model add/remove preference', () => {
  const unrelated = { providerID: 'other', modelID: 'b' };
  const snapshot = { hiddenModels: [{ providerID: 'fixture', modelID: 'a' }, unrelated], privateHostSetting: true };
  it('adds a model back without erasing another provider and keeps the patch narrow', () => {
    expect(settingsProviderModelsPatch(snapshot, 'fixture', ['a'], true)).toEqual({ hiddenModels: [unrelated] });
  });
  it('removes all selected models with no duplicated hidden identities', () => {
    expect(settingsProviderModelsPatch(snapshot, 'fixture', ['a', 'a', 'c'], false)).toEqual({ hiddenModels: [unrelated, { providerID: 'fixture', modelID: 'a' }, { providerID: 'fixture', modelID: 'c' }] });
  });
  it('never treats malformed preferences or failed settings reads as an empty set', () => {
    expect(() => settingsProviderModelsPatch({ hiddenModels: {} }, 'fixture', ['a'], true)).toThrow();
    expect(() => settingsProviderModelsPatch({ hiddenModels: [{}] }, 'fixture', ['a'], false)).toThrow();
    expect(() => settingsProviderModelsPatch({ success: false }, 'fixture', ['a'], true)).toThrow();
  });
});
