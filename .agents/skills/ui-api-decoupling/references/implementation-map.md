# Runtime Implementation Map

## Shared UI

- `packages/ui/src/lib/opencode/client.ts`: OpenCode v2 SDK wrapper, current-directory handling, runtime-aware SDK client.
- `packages/ui/src/lib/runtime-fetch.ts`: runtime HTTP URL resolution and auth while preserving SDK `Request` fidelity.
- `packages/ui/src/lib/runtime-url.ts`: browser/realtime URL construction.
- `packages/ui/src/lib/runtime-auth.ts`: bearer state and short-lived URL-token minting.
- `packages/ui/src/lib/api/types.ts`: shared `RuntimeAPIs` contract.
- `packages/ui/src/contexts/RuntimeAPIProvider.tsx`: React provider and runtime API wrappers.
- `packages/ui/src/hooks/useRuntimeAPIs.ts`: React consumption path.

## Web And Gateway Server

- `packages/web/src/runtimeConfig.ts`: initializes runtime URL/auth and web APIs.
- `packages/web/src/api/index.ts`: composes web `RuntimeAPIs`.
- `packages/gateway/src/server.ts`: gateway composition root registering domain routes and runtime fallback.
- `packages/gateway/src/core/router.ts`: `RouteTier` precedence and `SSE_PATH_PREFIXES` / `ALLOWED_WS_PATHS`.
- `packages/gateway/src/domains/auth/{service,security}.ts`: session, bearer, pairing, origin, and URL-token route gates.
- `packages/gateway/src/runtime/supervisor.ts`: multi-runtime dispatch and generic OpenCode pass-through fallback.

Explicit GCode routes (`RouteTier.GCODE_*`) must register before generic `/api/*` runtime pass-through (`RouteTier.RUNTIME_FALLBACK`).

> NSH native clients (`packages/nsh`) do not use React `RuntimeAPIs`; they talk directly to Gateway HTTP/SSE/WS endpoints via Swift/Java/Rust `RuntimeBridge`. See `packages/nsh/DOCUMENTATION.md`.

## Runtime Switching

`packages/ui/src/lib/runtime-switch.ts` updates endpoint/auth state and emits the runtime-change event. App roots reconnect SDK clients and reset runtime-scoped stores/transports.

Review every cache keyed only by session ID, directory, URL, or entity ID. Add runtime identity when local and remote runtimes can collide.

## Tests To Prefer

- HTTP/request fidelity: `packages/ui/src/lib/runtime-fetch.test.ts`
- URL/auth: `packages/ui/src/lib/runtime-url.test.ts`, `runtime-auth.test.ts`
- Gateway server & auth/realtime/relay: `packages/gateway/src/server.integration.test.ts`, `packages/gateway/src/domains/auth/auth-realtime-relay.test.ts`
- Gateway workspace/preview/config: `packages/gateway/src/domains/workspace/workspace-config-ops.test.ts`
- Gateway runtime & plugins: `packages/gateway/src/runtime/runtime-and-plugins.test.ts`

Run those files with `bunx vitest run --project @jimuqu/ui <file>`, `--project @jimuqu/gateway <file>`, `--project @jimuqu/web <file>` as appropriate. Also run focused tests beside new runtime implementations and validation required by each affected workspace.
