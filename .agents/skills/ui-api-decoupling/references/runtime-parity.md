# Runtime API And Parity

## Extending `RuntimeAPIs`

1. Add or extend the shared interface in `packages/ui/src/lib/api/types.ts`.
2. Implement web behavior under `packages/web/src/api/*` and compose it in `packages/web/src/api/index.ts`.
4. Register APIs through app entrypoints and consume via `RuntimeAPIProvider` hooks.

React components use `useRuntimeAPIs()` or `useRuntimeAPI()`. Non-React modules use `getRegisteredRuntimeAPIs()` only when hooks are impossible. Do not introduce direct reads of `window.__GCODE_RUNTIME_APIS__` in feature code.

## Shared Contract Rule

For every shared React UI capability, decide web, desktop, and mobile behavior explicitly. A stable unsupported response is acceptable; accidental fallthrough is not. When the capability also affects the Gateway HTTP/SSE/WS contract, check whether the NSH native client (`packages/nsh`, documented in `packages/nsh/DOCUMENTATION.md`) needs a matching change or explicit capability gate.
