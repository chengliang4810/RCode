export const speechDefaults = {
    asrContext: 'The speaker is discussing software development and technical tasks with an AI assistant. Speech may mix Mandarin Chinese and English within the same sentence. The conversation may cover requirements, system design, implementation, debugging, testing, deployment, and maintenance. Common software engineering terms include alpha, beta, release, stable, version, build, branch, commit, merge, pull request, code review, bug, fix, hotfix, patch, refactor, rollback, deploy, CI/CD, API, SDK, and CLI. Technical terms, product names, acronyms, and code identifiers may be spoken in English within otherwise Chinese sentences.',
    dictationEnabled: false,
    sttProvider: 'local' as 'local' | 'openai-compatible' | 'volcengine',
    sttServerUrl: 'http://localhost:8001/v1', sttApiKey: '', sttApiKeyConfigured: false,
    sttModel: 'deepdml/faster-whisper-large-v3-turbo-ct2', sttLocalModel: 'parakeet-tdt-0.6b-v2-int8', sttLanguage: '',
    configured: false, apiKey: '', asrResourceId: 'volc.seedasr.sauc.duration',
};

export type SpeechSettings = typeof speechDefaults;

export const speechSecretFields = new Set(['apiKey', 'sttApiKey']);

export function parseSpeechSettings(value: unknown): SpeechSettings {
    if (!value || typeof value !== 'object') throw new Error('Invalid speech settings');
    const record = value as Record<string, unknown>;
    const result = { ...speechDefaults };
    for (const key of Object.keys(speechDefaults) as Array<keyof SpeechSettings>) {
        if (speechSecretFields.has(key)) continue;
        if (key === 'asrContext' && record[key] === undefined) { result.asrContext = ''; continue; }
        if (typeof record[key] !== typeof speechDefaults[key]) throw new Error('Invalid speech settings');
        Object.assign(result, { [key]: record[key] });
    }
    if (!['local', 'openai-compatible', 'volcengine'].includes(result.sttProvider)) throw new Error('Invalid speech settings');
    return result;
}
