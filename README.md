# freepi-bridge

面向 Debian 12 / Linux 的 FreePi 兼容桥接服务：在本地提供 OpenAI 兼容 HTTP API，由 Rust bridge 模拟官方 FreePi CLI 的线上请求链路，使用 CLI JWT 调用官方模型；Python 负责多账号额度巡检、故障转移与状态通知。

仓库：<https://github.com/crossfff/freepi-bridge>

许可证：GPL-3.0-only（见 LICENSE）。

## 一套命令直接部署

目标机：Debian 12 bookworm（amd64 / arm64），systemd。Rust 编译在 Docker 多阶段构建内完成，宿主机只需要 Git、Python 3.11+、Docker Engine 与 Compose v2。

安装器同时支持 Compose v2 插件（`docker compose`）和独立的 v2 二进制（`docker-compose`，例如 `/usr/local/bin/docker-compose`）；只有 v1 会被拒绝。`/opt/freepi-bridge` 原地升级也受支持，代码更新不会覆盖运行时配置。

```bash
sudo apt-get update && sudo apt-get install -y git
sudo git clone https://github.com/crossfff/freepi-bridge.git /opt/freepi-bridge
cd /opt/freepi-bridge

# 如果还没有 Docker Engine / Compose v2：
sudo bash deploy/debian12/install-docker.sh

# 首次安装
sudo bash deploy/debian12/install.sh
```

首次运行会隐藏提示输入 FreePi CLI JWT；没有提供 `BRIDGE_API_KEY` 时自动生成强随机客户端 key。无需 API key 的额外服务，也不回显任何密钥。

### 首次安装完成的事

1. 校验 root、Python ≥3.11、Docker daemon、Compose v2、systemd。
2. 在 `/opt/freepi-bridge` 初始化代码与私有运行时配置：
   - `.env` 来自模板，默认 `PORT=8787`；
   - `tokens.json` 单账号或多账号池，`0600`，不进 Git；
   - `BRIDGE_API_KEY` 客户端 key，`0600`；
   - 自动生成 `data/tokens.json` 挂载镜像，属主 `1001:1001`。
3. `docker compose up -d --build` 构建 Debian bookworm 镜像并启动。
4. 等待 `/health` 返回 `ok:true` 和池状态。
5. 安装 `freepi-rotate.service` 与 `freepi-rotate.timer` 并启用定时器。
6. 升级重跑时保留现有 `.env`、`tokens.json`、`data/`、通知状态和日志，不覆盖生产凭据。

### 自动化提供 JWT

```bash
# 单个 JWT 文件 + 客户端 key 文件（仅 root 可读）
sudo env FREEPI_TOKEN_FILE=/root/freepi.jwt BRIDGE_API_KEY_FILE=/root/freepi-client.key \
  bash /opt/freepi-bridge/deploy/debian12/install.sh

# 多账号池：FreePi tokens.json JSON，或每行一个 JWT 的纯文本
sudo env FREEPI_TOKENS_FILE=/root/freepi-pool.json \
  bash /opt/freepi-bridge/deploy/debian12/install.sh
```

也可单独执行 `sudo python3 /opt/freepi-bridge/deploy/debian12/bootstrap_runtime.py --root /opt/freepi-bridge`。已有文件/非空字段优先保留；`FREEPI_TOKEN` 与 `FREEPI_TOKENS_FILE` 同时给出且 active 不一致会拒绝写入。

## 配置客户端

```bash
sudo sed -n 's/^BRIDGE_API_KEY=//p' /opt/freepi-bridge/.env
sudo sed -n 's/^PORT=//p' /opt/freepi-bridge/.env
```

- Base URL：`http://127.0.0.1:8787/v1`（以 `.env` 的 `PORT` 为准）
- API key：`.env` 的 `BRIDGE_API_KEY`
- 模型：`deepseek-v4.1-flash`、`particle`、`glm-5.3-flash`，或本机 `/v1/models`

```bash
export BRIDGE_API_KEY="$(sudo sed -n 's/^BRIDGE_API_KEY=//p' /opt/freepi-bridge/.env)"
PORT="$(sudo sed -n 's/^PORT=//p' /opt/freepi-bridge/.env | tail -n1)"; PORT="${PORT:-8787}"

curl -fsS "http://127.0.0.1:${PORT}/health"
curl -fsS -H "Authorization: Bearer ${BRIDGE_API_KEY}" "http://127.0.0.1:${PORT}/v1/models"

curl -fsS "http://127.0.0.1:${PORT}/v1/chat/completions" \
  -H 'Content-Type: application/json' \
  -H "Authorization: Bearer ${BRIDGE_API_KEY}" \
  -d '{"model":"deepseek-v4.1-flash","messages":[{"role":"user","content":"Reply with OK"}],"stream":false,"max_tokens":32}'
```

`/v1/models` 与 `/v1/chat/completions` 的认证是 `BRIDGE_API_KEY`，不是 FreePi JWT。Compose 只把端口发布到宿主机 `127.0.0.1`。

## 官方 CLI 请求链路模拟

协议基准来自实际运行官方 `free-pi-cli@0.6.45` 调用 `deepseek-v4.1-flash` 的抓包；逐字段记录见 [OFFICIAL_CLI_PROTOCOL.md](OFFICIAL_CLI_PROTOCOL.md)。

- `/client-version` 使用账号 JWT 与 `x-freepi-cost-exp:1` 获取实时目录，当前 `latest=0.6.45`，fallback 同为 `0.6.45`。
- 推理请求使用官方 SDK 形态：
  - `User-Agent: pi (<platform> <kernel-release>; <arch>)`
  - `Accept: application/json`
  - `x-client-version`、`x-session-id`、稳定的 turn 关联 `x-turn-id`
  - `x-stainless-arch/lang/os/package-version/retry-count/runtime/runtime-version/timeout`
  - `x-ad-context: none`、`x-freepi-tool-errors: v1:`
  - 渲染广告后的 `x-freepi-ad-token`
- 广告：`GET /ads/next?slot=banner` 使用 layout=2、context、trigger、os/arch、locale/timezone；缺少 `slot` 上游会返回 `400 invalid slot`。成功 `POST /ads/impression` 后把 click token 附到下一条 completion，并让 launch ad 与下一条 completion 复用同一 turn id。若当前请求直接收到 `403 ads_required`，则现场重新上报广告，把新鲜 click token 立即放进同一请求的重试头，SDK retry count 置1、turn id 不变。
- 426 自愈：收到 `upgrade_required` 后失效版本缓存、重读 `/client-version`，用刷新版本或内置官方版本重发一次，`x-stainless-retry-count` 从 0 变 1；第二次才可能返回错误。
- 响应透传：SSE 的 admission 注释、reasoning/content delta、stop、usage-only 块和 `[DONE]` 完整保留；非流式 OpenAI body 也可用。

bridge 不把官方 CLI 内部的 38 个本地工具与系统提示注入任意下游会话；下游消息保持自己的 OpenAI 语义，bridge 负责上游兼容传输与鉴权指纹。

## 多 JWT 聚合与零重启切换

- `tokens.json` 是规范池；`data/tokens.json` 是挂载给容器的镜像（属主1001、0600）。
- Rust bridge 每次获取 token 都读取挂载镜像的 `active/tokens`，`/health` 返回 `pool.active` 与 `pool.count`。
- `freepi-rotate.timer` 每10分钟探测当前账号，`remaining_usd_today` 是额度权威；daily credits 展示值不会被误判为总额度。
- systemd 以 `FREEPI_ROTATE_HOT_RELOAD=1` 运行：选中新账号后原子更新规范池、镜像池与 `.env`，等待 `/health.pool.active` 确认即完成。**正常切换不调用 Docker CLI、不重建容器、不中断服务**。热切换校验失败会恢复旧 `.env` 与旧 active。
- 瞬时 502/超时/DNS 做3次短退避探测，仍失败保留 active；401/403 或真实余额耗尽才切号；全部不可用只告警一次；恢复只通知一次。
- 冷却、失败状态、通知队列均原子写入并加锁；手工运行 rotator 默认保留冷切换事务用于诊断，systemd unit 使用热模式。

## Debian 12 低开销默认值

- Tokio worker 默认 2（`TOKIO_WORKER_THREADS=2`），不为每个宿主 CPU 建线程栈。
- Compose：`mem_limit=256m`、`cpus=1.0`、`pids_limit=64`、`no-new-privileges`；可通过 `FREEPI_MEMORY_LIMIT`、`FREEPI_CPUS` 调整。
- 镜像内自更新关闭：`FREEPI_AUTO_UPDATE=off`；镜像由 Compose 管理。
- Docker 日志限 10MB × 3；镜像健康检查60秒一次。
- systemd oneshot：`MemoryMax=64M`、`CPUQuota=20%`、`Nice=10`、`IOSchedulingClass=idle`、`TimeoutStartSec=15min`。
- 镜像基于 `debian:bookworm-slim`，仅运行单个 Rust 二进制；Python 仅 timer 时短暂执行，使用标准库无额外 venv。

## 验证

```bash
# Python 回归（本地，无真实凭据/网络）
python3 -m unittest discover -s tests -p 'test_*.py' -v

# 运行与诊断
cd /opt/freepi-bridge
sudo docker compose ps
sudo docker compose logs --tail 100 freepi-bridge
curl -fsS http://127.0.0.1:8787/health
sudo python3 rotate_freepi.py --dry-run
sudo systemctl start freepi-rotate.service
journalctl -u freepi-rotate.service -n 80 --no-pager
systemctl list-timers freepi-rotate.timer --all --no-pager
```

已执行的真实链路验证：官方 CLI 实际收到 `deepseek-v4.1-flash` 的 `OK` 与完整 SSE；本仓库提交在 Linux x86_64/aarch64、macOS x86_64/arm64、Windows 全部编译；编译产物对真实 `api.freepi.ai` 返回 `/v1/models` 36项、deepseek 非流式 `OK`、particle SSE `OK`+`[DONE]`；池 active 从0热切到1后，两个真实账号的 `request_count_today` 分别各自 +1，完成请求均 HTTP 200。

完整安装、更新、回滚、ASCII 排错表与验证边界见 [DEPLOY_DEBIAN12.md](DEPLOY_DEBIAN12.md)。

## 安全与许可

- `.env`、`tokens.json`、`data/*`、日志、备份、锁和 __pycache__ 均由 `.gitignore` 排除。
- 不提交真实 JWT、客户端 key、email、广告 click token 或 request id。
- GPL-3.0-only；见 [LICENSE](LICENSE)。
