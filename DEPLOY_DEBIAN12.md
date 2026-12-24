# FreePi bridge — Debian 12 / Linux 部署手册

仓库：<https://github.com/crossfff/freepi-bridge>

目标：Debian 12 bookworm（amd64/arm64）；其他带 systemd 与 Docker Compose v2 的现代 Linux 也可用。

固定安装目录：`/opt/freepi-bridge`。宿主机只需要 Git、Python 3.11+、Docker Engine 与 Compose v2；Rust 编译在 Docker 多阶段构建内完成。

## 1. 直接拉取部署

```bash
sudo apt-get update && sudo apt-get install -y git
sudo git clone https://github.com/crossfff/freepi-bridge.git /opt/freepi-bridge
cd /opt/freepi-bridge
sudo bash deploy/debian12/install.sh
```

全新机器若还没有 Docker / Compose v2，先运行仓库自带助手：

```bash
cd /opt/freepi-bridge
sudo bash deploy/debian12/install-docker.sh
```

该助手只面向 Debian 12，使用 Docker 官方 apt 仓库安装 `docker-ce`、`docker-ce-cli`、`containerd.io`、`docker-buildx-plugin`、`docker-compose-plugin`，并启用 `docker.service`。已有 Docker 可跳过。

### 首次安装会发生什么

1. 校验 root、Python ≥3.11、Docker daemon、Compose v2、systemd。Compose 优先使用插件 `docker compose`；若不存在则接受独立的 `docker-compose` v2+（会拒绝 v1）。后续构建、`ps` 使用同一探测结果。
2. 从当前 checkout 初始化 `/opt/freepi-bridge`（若已直接 clone 到该路径则原地使用）。
3. 执行 `deploy/debian12/bootstrap_runtime.py`：
   - 没有 `.env` 时从 `.env.example` 创建，默认 `PORT=8787`；
   - 没有 FreePi CLI JWT 时，在交互终端里隐藏输入并提示 `FreePi JWT (not echoed)`；
   - 未提供 `BRIDGE_API_KEY` 时用加密随机数生成 43 字符 URL-safe key；
   - 没有 `tokens.json` 时创建单账号池 `{"active":0,"tokens":[...],"cooldown":{}}`；
   - `.env`、`tokens.json` 均以 `0600` 原子写入，终端不打印任何密钥值。
4. 创建 `data/`，属主设为镜像内 UID/GID `1001:1001`，权限 `0700`。
5. 运行 Python 语法检查和仓库内单元测试（不访问上游）。
6. `docker compose up -d --build`，轮询 `http://127.0.0.1:${PORT}/health`。
7. 安装并启用 `freepi-rotate.timer`（开机后 2 分钟首次、之后每 10 分钟）。
8. 已有 `.env`、`tokens.json`、`data/`、通知状态和日志在重跑安装器时保留，不覆盖生产凭据。

### 自动化 / 多账号初始化

JWT 必须来自一次正常的官方 CLI 登录（`npx free-pi-cli@latest`），不要提交到 Git。可用方式：

```bash
# 单 JWT + 自备客户端 key，文件权限应为 0600
sudo env FREEPI_TOKEN_FILE=/root/freepi.jwt BRIDGE_API_KEY_FILE=/root/freepi-client.key \
  bash /opt/freepi-bridge/deploy/debian12/install.sh

# 多账号：JSON 池（tokens/active/cooldown，同 rotate_freepi.py 的 tokens.json）
# 或纯文本每行一个 JWT。只提供 FREEPI_TOKENS_FILE 时会自动取 active 对应的 JWT 写入 .env。
sudo env FREEPI_TOKENS_FILE=/root/freepi-pool.json \
  bash /opt/freepi-bridge/deploy/debian12/install.sh
```

也可直接调用初始化器：

```bash
sudo python3 /opt/freepi-bridge/deploy/debian12/bootstrap_runtime.py --root /opt/freepi-bridge
```

优先级：已经存在的非空 `.env`/`tokens.json` 永远保留；只有缺失或对应字段为空才补齐。已有池但缺 `.env` 时取池中 active JWT；已有 `.env` 但缺池时建立单账号池。`FREEPI_TOKEN` 与 `FREEPI_TOKENS_FILE` 同时提供但值不一致会直接报错，避免写错 active。

## 2. 配置你的客户端

```bash
# 只在需要配置客户端时于自己的终端查看；不要把输出写入公开日志
sudo sed -n 's/^BRIDGE_API_KEY=//p' /opt/freepi-bridge/.env
```

- Base URL：`http://127.0.0.1:8787/v1`；若 `.env` 写了别的 `PORT`（旧归档常见 `8797`），使用该端口。
- API key：`.env` 的 `BRIDGE_API_KEY`。
- 模型：`particle`、`deepseek-v4.1-flash`、`glm-5.3-flash`，或从本机 `/v1/models` 读取实时列表。

```bash
export BRIDGE_API_KEY="$(sudo sed -n 's/^BRIDGE_API_KEY=//p' /opt/freepi-bridge/.env)"
PORT="$(sudo sed -n 's/^PORT=//p' /opt/freepi-bridge/.env | tail -n1)"; PORT="${PORT:-8787}"

curl -fsS "http://127.0.0.1:${PORT}/health"
curl -fsS -H "Authorization: Bearer ${BRIDGE_API_KEY}" "http://127.0.0.1:${PORT}/v1/models"

curl -fsS "http://127.0.0.1:${PORT}/v1/chat/completions" \
  -H 'Content-Type: application/json' \
  -H "Authorization: Bearer ${BRIDGE_API_KEY}" \
  -d '{"model":"deepseek-v4.1-flash","messages":[{"role":"user","content":"Reply with OK"}],"stream":false,"max_tokens":24}'
```

`/v1/models` 和 `/v1/chat/completions` 的认证都是 `BRIDGE_API_KEY`，不是 FreePi JWT。Bridge 只监听宿主 loopback 映射；不要把该端口暴露到公网。

## 3. 官方客户端伪装与 HTTP 426 自愈

不是凭猜测补头：已用官方 `free-pi-cli@0.6.45` 实际调用 `deepseek-v4.1-flash`，抓取从 `/client-version`、广告资助到 completion、SSE 结束的完整链路。逐字段证据见 [OFFICIAL_CLI_PROTOCOL.md](OFFICIAL_CLI_PROTOCOL.md)。

捕获到的关键事实：

- `/client-version`：应用层头是 `Authorization` + `x-freepi-cost-exp: 1`，响应 `latest=0.6.45`、`min=0.6.28`。
- `/ads/next`：官方请求是 `GET /ads/next?slot=banner`，带 layout=2、`x-ad-context:none`、os=`win32`、arch=`x64`、时区/语言、session/turn、client version；授权广告返回 `ad_id` 与 `click_token`。缺少 `slot` 时实测上游返回 HTTP 400 `invalid slot`。
- 广告展示后 POST `/ads/impression`，成功则进入下一阶段。官方把该 `click_token` 作为 `x-freepi-ad-token` 放到下一次 completion，并沿用同一 `x-turn-id`。
- `POST /v1/chat/completions` 的真实请求头包含：`accept:application/json`、官方 `user-agent: pi (win32 10.0.26300; x64)`、`x-client-version:0.6.45`、`x-session-id`、`x-turn-id`、`x-ad-context:none`、`x-freepi-ad-token`、`x-freepi-tool-errors:v1:`，以及完整 `x-stainless-*`（arch/lang/os/package-version/retry-count/runtime/runtime-version/timeout）。
- 请求体：`model=deepseek-v4.1-flash`、`stream=true`、`stream_options.include_usage=true`、`store=false`、`max_completion_tokens=32768`、`reasoning_effort=medium`，另有官方 harness 自己的 25 KB system prompt 与 38 个本地工具定义。
- 响应：HTTP 200 SSE，先 `: admission established` 注释，再首块空 content/role、内容块 `OK`、stop 块、usage-only 块、`[DONE]`；模型 id 是 `deepseek-ai/deepseek-v4.1-flash-1214`。

Rust bridge 已按此实现：

1. `User-Agent` 按官方 SDK 形状生成 `pi (<平台> <内核release>; <架构>)`，Linux x86_64 为 `pi (linux 6.x; x64)`。
2. 版本发现发送官方 `x-freepi-cost-exp:1`；取回 live `latest`，固定回退更新为 `0.6.45`。
3. 每条 completion（首次、403/409/502 重试、426 重试）发送完整官方头。`x-stainless-retry-count` 首次0、426重发1；SDK runtime版本默认 `v24.16.0`，可用 `FREEPI_OFFICIAL_RUNTIME_VERSION` 调整。
4. 广告请求保留官方必需的 `GET /ads/next?slot=banner`，补全 layout/context/locale/os/arch。成功 impression 后保存 click token；下一次 completion 消费它并发送 `x-freepi-ad-token`。若某条请求显式收到 `403 ads_required`，bridge 会强制现场重新上报一次广告，把**新鲜 click token 立即注入该请求的同轮重试**，`x-stainless-retry-count` 置1并保持同一 turn id；旧 token 仅在现场广告失败时兜底。launch ad 的 turn id 被下一次 completion 复用，之后清掉 token。
5. 官方 38 个本地工具和 harness prompt 属于官方 CLI 进程，不能注入任意下游会话；bridge 保留下游 OpenAI body 语义，只模拟上游传输与字段。直接用普通消息 + 正确头已实测返回真实 completion，说明大段 harness 不是签名门槛。
6. 收到含 `upgrade_required` 的 426：清掉版本缓存重读；版本变化或与内置 `0.6.45` 不同则用新版本重发一次；第二次仍失败才透传错误。

独立实测的 426 门：只有 Authorization →426；`x-client-version:0.6.27` →426；当前 `0.6.45` →200。客户端只需连本机 `http://127.0.0.1:<PORT>/v1` 并带 `BRIDGE_API_KEY`，请求伪装由 bridge 完成，不必申请另一套 API key。

## 4. 多账号 JWT 故障转移与热切换

新部署中，`tokens.json` 是规范池，`data/tokens.json` 是挂载给容器的镜像。Compose 传
`FREEPI_TOKENS_FILE=/home/bridge/.freepi-bridge/tokens.json`。Rust bridge 每次取 token 时读取该小文件，
因此 systemd oneshot 选中新账号后只需原子更新 `active` 指针，下一个请求立即使用新 JWT，**不调用 Docker、不重建容器、不中断服务**。`/health` 返回 `pool.active`（从1开始）和 `pool.count`；rotator 必须看到预期 active 才提交通知，否则恢复旧 `.env`、旧池并报告失败。启动时若容器曾重启，`.env` 也已写好新 JWT 作为冷启动后备。

旧部署/人工 `--dry-run` 仍兼容。仅在显式热切换失败或手动冷操作时才会走 Compose；`FREEPI_ROTATE_HOT_RELOAD=1` 已写入 systemd service，直接手工运行 `python3 rotate_freepi.py` 默认仍是冷事务，便于诊断。

`rotate_freepi.py` 由 systemd oneshot 执行，默认根目录 `/opt/freepi-bridge`，Python 3.11 标准库，无 pip 依赖。

1. 读取 active JWT，`GET ${FREEPI_BASE_URL}/me`（从 `.env` 取 base）。
2. 401/403 → `invalid`；余额耗尽 → `exhausted`；2xx → `ok`；其它 5xx/429/超时/DNS/非法 JSON/缺字段 → `unknown`。
3. `unknown` 做 `FREEPI_PROBE_RETRIES=3` 次指数退避（默认延迟 2s、4s）；仍失败则保留 active 并退出 0，不切号。
4. **额度以 `remaining_usd_today` 为准**。`remaining_usd_today` 可大于 `cap_usd_today`，因为 bonus/premium 已折算进可支配 USD；`remaining_credits_today` 只是 daily 展示桶，可能为 0 而仍有 bonus。旧实现用 `credits<=0` 判耗尽会提前切走可用账号。新实现同时把 `credit_usd`、`bonus_wallet_credits` 作为保底；只有 USD 字段整体缺失才退回 credits。
5. 从下一把开始环形探测；未到 cooldown 恢复时间的候选跳过；候选耗尽写 `refill_at`。
6. 选中健康候选后：
   - systemd 热模式（`FREEPI_ROTATE_HOT_RELOAD=1`）：先原子写 `.env` 供冷启动后备，再写规范 `tokens.json` 与挂载镜像 `data/tokens.json`（属主1001、0600）；轮询 `/health.pool.active` 确认运行中的 Rust bridge 已看到新 active，成功才入队通知。失败恢复旧 `.env` 与旧 active 指针。
   - 手工冷模式（默认未设热标志）：原子替换 `.env` → `docker compose up -d --force-recreate`，带返回码/超时/健康检查与旧容器回滚，用于诊断或兼容旧二进制。
7. 全部不可用时只入队一次告警；健康 active 自动恢复时会清除 `unavailable/switch_failed` 并通知一次。
8. `tokens.json`、通知状态、`.env` 用同目录临时文件＋`fsync`＋`os.replace`；rotate 与 `--report` 共用 `.rotate.lock`；通知队列按行去重。
9. `--dry-run` 真只读：不改 tokens/env/通知/容器。`--report` 只排空待推送队列，空则静默。

### 可调变量

写在 `/etc/systemd/system/freepi-rotate.service.d/override.conf` 的 `[Service]` `Environment=`，或手工运行时 export：

| 变量 | 默认 | 含义 |
|---|---|---|
| `FREEPI_ROTATE_DIR` | `/opt/freepi-bridge` | 状态/配置根；脚本路径仍由 unit 指定 |
| `FREEPI_BASE_URL` | `.env` 或 `https://api.freepi.ai` | 上游 API base |
| `FREEPI_ROTATE_API_URL` | 未设 | 完整覆盖 `/me` URL（测试镜像） |
| `FREEPI_ROTATE_HEALTH_URL` | `http://127.0.0.1:${PORT}/health` | 本地健康检查 URL |
| `FREEPI_COMPOSE_CMD` | 自动探测 `docker compose` → `docker-compose` | 自定义 Compose 可执行命令 |
| `FREEPI_PROBE_TIMEOUT` / `FREEPI_PROBE_RETRIES` / `FREEPI_PROBE_RETRY_DELAY` | `20` / `3` / `2` | 探测超时秒、总尝试、首退避秒 |
| `FREEPI_COMPOSE_TIMEOUT` | `180` | Compose 超时秒 |
| `FREEPI_HEALTH_TIMEOUT` / `FREEPI_HEALTH_INTERVAL` | `60` / `1` | 重建后探活总时长/间隔秒 |
| `FREEPI_ROTATE_HOT_RELOAD` | 未设（systemd unit 设 `1`） | `1` 时只原子切换池并验证 `/health.pool.active`，不重启容器 |
| `FREEPI_BRIDGE_UID` | `1001` | 热切换镜像池文件属主，匹配容器用户 |

Docker 运行时变量在 `.env`，Compose 传给容器：`FREEPI_TOKEN`（冷启动后备）、`FREEPI_TOKENS_FILE`（热池）、`BRIDGE_API_KEY`、`FREEPI_BASE_URL`、`FREEPI_AUTO_AD`、`FREEPI_AD_REFRESH_SECS`、`FREEPI_BRIDGE_INSECURE`、`FREEPI_AUTO_UPDATE`、`TOKIO_WORKER_THREADS`、`TZ`。Compose 默认 `FREEPI_AUTO_UPDATE=off`。

低开销默认值：Tokio 2 worker；容器限额 `FREEPI_MEMORY_LIMIT=256m`、`FREEPI_CPUS=1.0`、PIDs 64、`no-new-privileges`；镜像健康检查每60秒；日志每文件10MB最多3份；systemd oneshot 限制 `MemoryMax=64M`、`CPUQuota=20%`、`Nice=10`、`IOSchedulingClass=idle`。可在 `.env` 提高限额或 `sudo systemctl edit freepi-rotate.service` 调整。

## 5. 验证与运维

```bash
cd /opt/freepi-bridge
sudo docker compose ps
sudo docker compose logs --tail 100 freepi-bridge
curl -fsS http://127.0.0.1:8787/health   # 新版本含 pool.active / pool.count
sudo python3 rotate_freepi.py --dry-run
sudo systemctl start freepi-rotate.service
systemctl status freepi-rotate.service --no-pager
systemctl list-timers freepi-rotate.timer --all --no-pager
journalctl -u freepi-rotate.service -n 80 --no-pager
stat -c '%a %U:%G %n' rotate_freepi.py .env tokens.json data data/config.env 2>/dev/null || true
```

- 健康时 `rotate.log` 可能长时间不追加，这是正常；判断 timer 是否运行看 `systemctl list-timers`。
- `rotate.log` 用宿主机本地时区；`refill_at` 是 UTC，比较前 `date -u`。
- API key 查看：`sudo sed -n 's/^BRIDGE_API_KEY=//p' /opt/freepi-bridge/.env`，只在私有终端执行。
- 热切换后 `rotate.log` 应出现「热切换成功，无需重启容器」，`docker inspect` 的 StartedAt 不变；`/health.pool.active` 指向新账号序号。

## 6. 从 Git 更新

```bash
sudo systemctl stop freepi-rotate.timer
cd /opt/freepi-bridge
sudo git pull --ff-only
sudo bash deploy/debian12/install.sh
sudo systemctl start freepi-rotate.timer
```

安装器在相同路径且已有代码时不会覆盖运行时凭据/状态。若需回滚：`sudo git log --oneline -10`，`sudo git checkout <previous-commit>`，重跑安装器重建镜像，之后想继续更新可 `sudo git switch main`。不要删除 `data/` 或提交 `.env`、`tokens.json`、日志。

手动备份（包含密钥，保持 `0600`）：

```bash
sudo install -d -m 0700 /var/backups/freepi
sudo tar -C /opt -czf /var/backups/freepi/freepi-bridge-$(date +%Y%m%d-%H%M%S).tgz freepi-bridge
```

## 7. 排错速查

| 报错 | 原因 | 处理 |
|---|---|---|
| `no FreePi JWT configured` | 非交互运行且没给 token 源 | 交互重跑，或传 `FREEPI_TOKEN_FILE` / `FREEPI_TOKENS_FILE` |
| `FREEPI_TOKEN differs from active token...` | 同时给出互相矛盾的 token 与池 | 只保留一种来源；已有文件优先保留 |
| `Docker Compose not found` / v2 required | 既无 `docker compose` 插件，也无独立 `docker-compose` v2+；或 `FREEPI_COMPOSE_CMD` 错 | `docker compose version` 或 `docker-compose version`（须 2.x）；必要时运行 `install-docker.sh` |
| `Docker Compose exited 1: ...` | daemon/配置/拉镜像/端口错误；已自动回滚 | 看脱敏后的日志；手工 `docker compose config -q`、`docker compose up -d --build`、`docker compose logs` |
| `did not become healthy ...` | Compose 成功但容器未在 timeout 内就绪；已还原旧 env 并尝试恢复旧容器 | `docker compose ps/logs`；确认 `data/` 属主 1001、端口占用、镜像成功构建 |
| `全部 JWT 不可用` | 所有池成员 invalid 或可支配 USD ≤0 | 不要盲目换 token；逐账号查官方 CLI `/usage` 或 `/me/stats`，真耗尽/401/403 才补新 JWT |
| 日志只出现 `上游暂时不可达 ... 502` | 上游瞬时故障，未切号 | 对照官方 CLI `/status`；偶发正常，持续查 DNS/出口/系统时间 |
| HTTP 426 unofficial client | 客户端绕过 bridge 直连；或运行的是未含本轮伪装修复的旧镜像 | 更新并重建镜像；客户端改连本机 bridge；见第 3 节 |
| `401 Invalid bridge API key` | 客户端拿 FreePi JWT 或空值当 bridge key | 用 `.env` 的 `BRIDGE_API_KEY` |
| `403 ads_required` | 账号尚未完成 ad impression | `docker compose logs | grep 'ad impression'`；确认 `FREEPI_AUTO_AD`、刷新间隔 ≥30s |
| `409 concurrent_session` | 同账号被另一 CLI 占会话槽 | bridge 会自动 `/session/reset` 重试；仍冲突先关闭另一端 |
| `429 hourly_ceiling/daily_cap/rolling_cap/global_cap/premium_allowance` | 真限流/配额 | 等 refill/Retry-After，选可用模型，增加池账号 |
| `upgrade_required` 伴随低版本号 | 上游提高了 min，bridge 缓存 stale | `docker compose restart freepi-bridge`；若仍低，更新仓库并重建镜像 |

## 8. 测试与验证边界

上游 workflow 保留 Rust `cargo test --locked`；本 fork 维护时在 Linux CI 构建矩阵实际编译各平台二进制，并在本地运行 Python supervisor/bootstrap 测试与 Bash 语法检查。Python 测试全部用 mock/临时目录/公开哑元值，不使用真实 JWT，也不访问 FreePi。

本地开发验证：

```bash
python3 -m unittest discover -s tests -p 'test_*.py' -v   # 本 fork 42 项：含热切换成功/回滚、轮询镜像、bootstrap
bash -n deploy/debian12/install.sh deploy/debian12/install-docker.sh
docker build -t freepi-bridge:local .
```

官方协议基准不是文档猜测，而是实际运行 `free-pi-cli@0.6.45` 抓到的完整请求/响应链，脱敏解析见 [OFFICIAL_CLI_PROTOCOL.md](OFFICIAL_CLI_PROTOCOL.md)。发布前验证包括：

- 官方 CLI 实际调用 `deepseek-v4.1-flash`，收到 `OK` 和完整 SSE；
- 从本仓库提交在 GitHub Actions 实际编译出的多平台二进制；
- 该补丁版对真实 `api.freepi.ai`：`/health`、`/v1/models`（36）、deepseek 非流式（200，内容 `OK`）、particle SSE（200，内容 `OK` 且 `[DONE]`）；
- 426 对照：缺版本头或旧版本拒绝，携带当前官方指纹成功；Rust 回归覆盖 426 刷新重试、官方头、广告 token 关联、池热重载；
- Python 回归覆盖多账号余额判定、重试、无重启热切换、回滚、幂等引导。

真实官方 JWT、email、click_token、request id 不写入仓库。完整 Debian systemd/Docker 的最终验收仍以目标 Debian 12 机器按第 5 节执行为准。
