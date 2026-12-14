const aliases = new Map<string, string>([
    ['codex', 'openai'], ['chatgpt', 'openai'], ['claude', 'anthropic'],
    ['gemini', 'google'], ['antigravity', 'google'], ['agy', 'google'],
    ['evroc-ai', 'evroc'], ['evrocai', 'evroc'],
    ['ollama-cloud', 'ollama'], ['grok', 'xai'],
    ['supergrok', 'xai'], ['zcode', 'zai-coding-plan'], ['wafer-ai', 'wafer.ai'], ['wafer', 'wafer.ai'],
]);

/** Shared candidate order; each runtime supplies its actual local artwork catalog. */
export function getProviderLogoCandidates(providerId: string | null | undefined, available: ReadonlySet<string>): string[] {
    let brandId = providerId;
    if (brandId && /%[0-9a-f]{2}/i.test(brandId)) {
        try { brandId = decodeURIComponent(brandId); }
        catch { /* keep the raw id; keyword matching still applies */ }
    }
    const normalized = (brandId ?? '').toLowerCase().trim().replace(/^models\./, '').replace(/^provider\./, '').replace(/\s+/g, '-');
    if (!normalized) return [];
    const compact = normalized.replace(/[^a-z0-9_\-./:]/g, '');
    const primary = compact.split(/[/:]/)[0] || compact;
    const candidates = [aliases.get(compact), aliases.get(primary), compact, primary].filter((value): value is string => Boolean(value));
    for (const keyword of normalized.split(/[^a-z0-9]+/)) {
        const brand = aliases.get(keyword) ?? keyword;
        if (available.has(brand)) candidates.push(brand);
    }
    return [...new Set(candidates)];
}
