import { settingsEngineFixtureScope } from './settings-engine-fixture-scope.js';

export function createHost() {
  const scope = settingsEngineFixtureScope('provider-tour');
  return { call(name, input) {
    if (name === 'connection.list') return scope.connection(input);
    if (name !== 'runtime.request') throw new Error('Unexpected call');
    scope.admit(input);
    throw new Error('Unexpected provider request');
  } };
}
