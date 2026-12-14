# 本地 HTTPS 代理

`Caddyfile` 是可选的本地开发示例：它将端口 3443 转发到 `[::1]:3001`，使用 `/tmp/localhost.crt` 和 `/tmp/localhost.key` 处的证书。请根据你的本地环境调整上游和证书路径。从仓库根目录启动 Caddy 时，传入 `--config deploy/dev/Caddyfile`。
