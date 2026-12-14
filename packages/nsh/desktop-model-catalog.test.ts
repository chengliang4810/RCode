import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { beforeEach, describe, expect, it } from 'vitest';
import type { Row } from './model';
import {
  cacheDesktopCatalog,
  cachePrimaryAgents,
  cachedPrimaryAgentsFor,
  cachedCatalogFor,
  cachedCatalogProvidersFor,
  clearDesktopCatalogCache,
  nextThinkingVariant,
  parseDesktopProviderCatalog,
  resolveModelDisplayName,
  resolveNewSessionDefaultSelection,
} from './desktop-model-catalog';

it('replaces a previously populated agent cache with an authoritative empty catalog in its own scope', () => {
  cachePrimaryAgents('first', '/repo', ['build']);
  cachePrimaryAgents('second', '/repo', ['review']);
  cachePrimaryAgents('first', '/repo', []);
  expect(cachedPrimaryAgentsFor('first', '/repo')).toEqual([]);
  expect(cachedPrimaryAgentsFor('second', '/repo')).toEqual(['review']);
  clearDesktopCatalogCache();
});

const ARRAY_PROVIDERS_PAYLOAD = {
  schemaVersion: 1,
  providers: [
    {
      id: 'agy-tui',
      name: 'AGY',
      models: [
        {
          id: 'gemini-4-neon',
          name: 'Gemini 4 Neon',
          variants: { high: {}, low: {}, medium: {} },
          limit: { context: 1_000_000 },
        },
      ],
    },
    {
      id: 'codex',
      name: 'Codex',
      models: [
        {
          id: 'gpt-6.2-sol',
          name: 'GPT-6.2 Sol',
          variants: ['medium', 'high', 'low'],
          limit: { context: 400_000 },
        },
        {
          id: 'gpt-mini-plain',
          name: 'GPT Mini Plain',
        },
      ],
    },
  ],
};

const RECORD_PROVIDERS_PAYLOAD = [
  {
    id: 'agy-tui',
    models: {
      'gemini-4-neon': {
        name: 'Gemini 4 Neon',
        variants: [{ id: 'low' }, { name: 'medium' }, { key: 'high' }],
        limit: { context: 1_000_000 },
      },
    },
  },
  {
    id: 'codex',
    models: {
      'gpt-6.2-sol': {
        id: 'gpt-6.2-sol',
        name: 'GPT-6.2 Sol',
        variants: { low: {}, high: {} },
      },
    },
  },
];

describe('desktop-model-catalog', () => {
  beforeEach(() => {
    clearDesktopCatalogCache();
  });

  describe('parseDesktopProviderCatalog', () => {
    it('parses provider.models as Array and orders variants canonically', () => {
      const catalog = parseDesktopProviderCatalog(ARRAY_PROVIDERS_PAYLOAD);
      expect(catalog).toEqual([
        {
          providerID: 'agy-tui',
          id: 'gemini-4-neon',
          name: 'Gemini 4 Neon',
          variants: ['low', 'medium', 'high'],
          contextLimit: 1_000_000,
        },
        {
          providerID: 'codex',
          id: 'gpt-6.2-sol',
          name: 'GPT-6.2 Sol',
          variants: ['low', 'medium', 'high'],
          contextLimit: 400_000,
        },
        {
          providerID: 'codex',
          id: 'gpt-mini-plain',
          name: 'GPT Mini Plain',
          variants: [],
        },
      ]);
    });

    it('parses raw provider arrays with Record<string, Model> and object variants', () => {
      const catalog = parseDesktopProviderCatalog(RECORD_PROVIDERS_PAYLOAD);
      expect(catalog).toEqual([
        {
          providerID: 'agy-tui',
          id: 'gemini-4-neon',
          name: 'Gemini 4 Neon',
          variants: ['low', 'medium', 'high'],
          contextLimit: 1_000_000,
        },
        {
          providerID: 'codex',
          id: 'gpt-6.2-sol',
          name: 'GPT-6.2 Sol',
          variants: ['low', 'high'],
        },
      ]);
    });
  });

  describe('resolveModelDisplayName', () => {
    const catalog = parseDesktopProviderCatalog(ARRAY_PROVIDERS_PAYLOAD);

    it('resolves exact (providerID, modelID) to human display names', () => {
      expect(resolveModelDisplayName('agy-tui', 'gemini-4-neon', catalog)).toBe('Gemini 4 Neon');
      expect(resolveModelDisplayName('codex', 'gpt-6.2-sol', catalog)).toBe('GPT-6.2 Sol');
    });

    it('resolves slash-prefixed provider/model strings even without separate providerID', () => {
      expect(resolveModelDisplayName(undefined, 'codex/gpt-6.2-sol', catalog)).toBe('GPT-6.2 Sol');
      expect(resolveModelDisplayName('codex', 'codex/gpt-6.2-sol', catalog)).toBe('GPT-6.2 Sol');
      expect(resolveModelDisplayName(undefined, 'agy-tui/gemini-4-neon', catalog)).toBe(
        'Gemini 4 Neon',
      );
    });

    it('humanizes slug-style or missing catalog names identically to webview modelDisplay', () => {
      const slugCatalog = parseDesktopProviderCatalog([
        {
          id: 'example-vsp-claude',
          models: [
            { id: 'vsp-claude/claude/claude-sonnet-5-5' },
            { id: 'group/auto-deepseek-v4-1-flash', name: 'Deepseek-V4.1-Flash' },
            { id: 'vsp-claude/claude/claude-opus-5-5', name: 'vsp-claude/claude/claude-opus-5-5' },
          ],
        },
      ]);
      expect(resolveModelDisplayName('example-vsp-claude', 'vsp-claude/claude/claude-sonnet-5-5', slugCatalog)).toBe(
        'Claude Sonnet 5.5',
      );
      expect(resolveModelDisplayName('example-vsp-claude', 'group/auto-deepseek-v4-1-flash', slugCatalog)).toBe(
        'DeepSeek V4.1 Flash',
      );
      expect(resolveModelDisplayName('example-vsp-claude', 'vsp-claude/claude/claude-opus-5-5', slugCatalog)).toBe(
        'Claude Opus 5.5',
      );
    });

    it('falls back to id-only lookup and humanized modelID when absent from catalog', () => {
      expect(resolveModelDisplayName(undefined, 'gemini-4-neon', catalog)).toBe('Gemini 4 Neon');
      expect(resolveModelDisplayName('unknown', 'custom-model-v1', catalog)).toBe('Custom Model V1');
      expect(resolveModelDisplayName('example-vsp-claude', 'vsp-claude/claude/claude-sonnet-5-5', [])).toBe(
        'Claude Sonnet 5.5',
      );
      expect(resolveModelDisplayName('codex', 'codex/gpt-6.2-sol#high', [])).toBe('GPT-6.2 Sol');
      expect(resolveModelDisplayName(undefined, undefined, catalog)).toBe('');
    });
  });

  describe('resolveNewSessionDefaultSelection', () => {
    const providers: Row[] = [
      {
        id: 'agy-tui',
        models: [
          { id: 'gemini-4-neon', name: 'Gemini 4 Neon', variants: { low: {}, medium: {}, high: {} } },
        ],
      },
      {
        id: 'codex',
        models: [
          { id: 'gpt-6.2-sol', name: 'GPT-6.2 Sol', variants: { low: {}, high: {} } },
          { id: 'gpt-agent-pinned', name: 'GPT Agent Pinned', variants: { medium: {} } },
          { id: 'gpt-config', name: 'GPT Runtime Config' },
          { id: 'gpt-recent', name: 'GPT Recent' },
        ],
      },
    ];

    const agents: Row[] = [
      {
        id: 'build',
        name: 'build',
        mode: 'primary',
        model: { providerID: 'codex', modelID: 'gpt-agent-pinned' },
        variant: 'medium',
      },
      { id: 'plan', name: 'plan', mode: 'primary' },
    ];

    it('uses the last admitted model across projects and ignores defaults and picker history', () => {
      const settings = { defaultAgent: 'build', defaultModel: 'codex/gpt-config', projects: [{ defaultModel: 'agy-tui/gemini-4-neon' }], recentModels: [{ providerID: 'codex', modelID: 'gpt-recent' }] };
      const last = { providerID: 'codex', id: 'gpt-6.2-sol', variant: 'high' };
      expect(resolveNewSessionDefaultSelection({ agents, providers, settings, last })).toEqual({ agent: 'build', model: last });
      expect(resolveNewSessionDefaultSelection({ agents, providers, settings, last: { ...last, variant: 'removed' } }).model).toEqual({ providerID: 'codex', id: last.id });
      expect(resolveNewSessionDefaultSelection({ agents, providers, settings, last: { ...last, id: 'missing' } }).model).toEqual({ providerID: 'codex', id: 'gpt-agent-pinned', variant: 'medium' });
      expect(resolveNewSessionDefaultSelection({ agents, providers, settings: { ...settings, defaultAgent: 'plan' } }).model).toEqual({ providerID: 'agy-tui', id: 'gemini-4-neon' });
    });
  });

  describe('nextThinkingVariant', () => {
    const catalog = parseDesktopProviderCatalog(ARRAY_PROVIDERS_PAYLOAD);

    it('cycles Default -> low -> medium -> high -> Default', () => {
      expect(nextThinkingVariant('agy-tui', 'gemini-4-neon', undefined, catalog)).toBe('low');
      expect(nextThinkingVariant('agy-tui', 'gemini-4-neon', 'default', catalog)).toBe('low');
      expect(nextThinkingVariant('agy-tui', 'gemini-4-neon', 'low', catalog)).toBe('medium');
      expect(nextThinkingVariant('agy-tui', 'gemini-4-neon', 'medium', catalog)).toBe('high');
      expect(nextThinkingVariant('agy-tui', 'gemini-4-neon', 'high', catalog)).toBeUndefined();
    });

    it('returns null when the model has no variants or is not in catalog', () => {
      expect(nextThinkingVariant('codex', 'gpt-mini-plain', undefined, catalog)).toBeNull();
      expect(nextThinkingVariant('codex', 'nonexistent', undefined, catalog)).toBeNull();
    });
  });

  describe('host+directory catalog cache', () => {
    it('caches and clears parsed models & providers per host scope and directory', () => {
      const models = cacheDesktopCatalog('host-1:auth-1', '/repo/a/', ARRAY_PROVIDERS_PAYLOAD);
      expect(models).toHaveLength(3);
      expect(cachedCatalogFor('host-1:auth-1', '/repo/a')).toEqual(models);
      expect(cachedCatalogProvidersFor('host-1:auth-1', '/repo/a')).toHaveLength(2);
      expect(cachedCatalogFor('host-2:auth-1', '/repo/a')).toBeUndefined();

      clearDesktopCatalogCache('host-1:auth-1');
      expect(cachedCatalogFor('host-1:auth-1', '/repo/a')).toBeUndefined();
    });
  });

  describe('NSH mobile alignment in desktop-new-session.tsx', () => {
    const nshDir = path.dirname(fileURLToPath(import.meta.url));
    const source = readFileSync(path.join(nshDir, 'desktop-new-session.tsx'), 'utf8');

    it('uses shared createNewSessionCatalog + stableCatalogScope + catalogHydrationRevision like NSH mobile', () => {
      expect(source).toContain("import { changedAgentCatalog, catalogHydrationRevision, stableCatalogScope } from './catalog-persistence'");
      expect(source).toContain("import { createNewSessionCatalog } from './new-session-selection'");
      expect(source).toContain('createNewSessionCatalog(dir, isCurrent, catalogRequest, cScope)');
      expect(source).not.toContain('remoteDraft(');
      expect(source).toContain('catalogHydrationRevision()');
      expect(source).toContain('selCat.syncFromCache()');
    });

    it('decouples starter commands/skills loading from model/agent default selection and retries cold-start empty catalogs', () => {
      expect(source).toContain("await nextCatalog.load('model')");
      expect(source).toContain("await nextCatalog.load('agent')");
      expect(source).toContain('nextCatalog.loadRuntimeDefaults()');
      expect(source).toContain('selectionRetryTimer.schedule');
      expect(source).toContain('startersHydrateSerial');
      expect(source).not.toContain(
        "req(`/api/config/catalog/providers${dir ? `?${query(dir)}` : ''}`),\n        req('/api/config/settings'),\n        req(`/api/agent${dir ? `?${query(dir)}` : ''}`),\n        req(`/api/config${dir ? `?${query(dir)}` : ''}`),\n        req(`/api/command${dir ? `?${query(dir)}` : ''}`)",
      );
    });

    it('resets manual selection override when switching to a different project', () => {
      const selectProjectStart = source.indexOf('function selectProject(proj: Project)');
      const selectProjectEnd = source.indexOf('function openProjectPicker()');
      expect(selectProjectStart).toBeGreaterThan(-1);
      expect(selectProjectEnd).toBeGreaterThan(selectProjectStart);
      const selectProjectBody = source.slice(selectProjectStart, selectProjectEnd);
      expect(selectProjectBody).toContain('proj.id !== selectedProject()?.id');
      expect(selectProjectBody).toContain('userManuallyPickedModel: false');
      expect(selectProjectBody).toContain('userManuallyPickedAgent: false');
    });
  });
});
