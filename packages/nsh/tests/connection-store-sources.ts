import { readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { expect } from 'vitest';

export function connectionStoreSources(root: string, temporary: string): [string, string] {
    let source = readFileSync(path.join(root, 'ios/ConnectionStore.swift'), 'utf8').replace(/import Security\r?\n/, '');
    const opening = source.indexOf('    init() throws {'), selected = source.indexOf('    var selected:', opening);
    expect(opening).toBeGreaterThan(0); expect(selected).toBeGreaterThan(opening);
    source = source.slice(0, opening) + `    var failWrites = false
    private(set) var persisted: Data?
    init(memoryData: Data? = nil, failWrites: Bool = false) throws {
        self.failWrites = failWrites; persisted = memoryData
        state = try memoryData.map { try JSONDecoder().decode(State.self, from: $0) } ?? State()
    }
` + source.slice(selected);
    const writing = source.indexOf('    private func persist(_ data: Data) throws {'), saving = source.indexOf('    func save(', writing);
    expect(saving).toBeGreaterThan(writing);
    source = source.slice(0, writing) + `    private func persist(_ data: Data) throws {
        if failWrites { throw ConnectionEditorFailure.storage }
        persisted = data
    }
` + source.slice(saving);
    expect(source).not.toMatch(/SecItem|kSec|import Security/);
    const store = path.join(temporary, 'Store.swift');
    writeFileSync(store, source);
    return [store, path.join(root, 'ios/connection-editor.swift')];
}
