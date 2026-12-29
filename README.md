# 聆汐 · Linxi（v0.1.0 源码维护版）

> 本 README 保留了旧版 Sonora 阶段的工程验收记录，供内核回归参考；用户可见产品名为「聆汐 · Linxi」。前端安装与构建统一使用 `pnpm`（`pnpm install` / `pnpm build` / `pnpm dev`）。Rust crate / 可执行文件名中的 `sonora` 为兼容旧数据的内部标识。

多源本地 / 家庭 NAS / 网盘音乐播放器的 Tauri v2 + Rust + React 工程。
本仓库是**可构建、核心模块有测试的部分交付**；尚不是全部验收项均完成的发行版。
缺口见下方“真实验证状态与未完成项”，请以那里为准。

> [!IMPORTANT]
> **网盘实测范围与 OpenList 协议参考**
>
> 网盘接入目前**只实际验证过 115 网盘与 NAS（已挂载目录）**。夸克、天翼、123、移动云盘、Google Drive、WebDAV 等其余通道尚未使用真实账号完成连接、浏览、播放与端到端测试；这些通道可能无法使用，请勿视为稳定可用。
>
> 部分云盘驱动、请求参数与预设参考了 [OpenList](https://github.com/OpenListTeam/OpenList) 的公开协议实现，在此致谢。OpenList 仅作为协议与行为参考，本项目不捆绑 OpenList 二进制，也不在运行时依赖其 Go 服务。仓库中的单元测试或本地回环测试不等同于真实账号实测；测试结果与问题欢迎通过 Issue 反馈。

## 工程结构

| 路径 | 内容 |
|---|---|
| `crates/core-model` | 共享 DTO、设置、播放状态、`AudioSourceReader` 契约 |
| `crates/audio-engine` | Symphonia 解码、`cpal` 输出、`ringbuf` 预分配环形缓冲、虚拟声卡测试后端 |
| `crates/library` | `rusqlite` WAL 曲库、`lofty` 内嵌标签、LRC、封面、三模式暂存扫描、歌单、快照 |
| `crates/storage` | 本地/已挂载 SMB、WebDAV、OpenList 参考的云驱动、HTTP Range 读取器、AES-GCM 凭据保险库 |
| `crates/sync` | WebDAV 条件写、412 重试、设置/用户状态合并、gzip 曲库快照 |
| `crates/app-core` | 设置存储、曲库/歌单门面、扫描作业、播放协调、同步编排 |
| `apps/desktop/src-tauri` | Tauri 命令层、状态泵、桌面歌词/解锁胶囊窗口控制 |
| `apps/desktop/src` | React/TypeScript/Tailwind 主界面、独立沉浸歌词页、七种桌面歌词样式、浏览器演示适配器 |

各子系统的细节和 API 见 `crates/library/README.md`、`crates/storage/README.md` 与源码文档。

## 已验证结果

以下结果在本次交付环境真实执行：

- `cargo check --workspace --offline`：退出码 0。
- `cargo test --workspace --offline`：全量通过，合计 **178 passed, 0 failed** = 本项目 89 项（app-core 10、audio-engine 14、library 12、storage 43、sync 10）+ 内嵌纯 Rust `opus-rs` 源码自带的 89 项单元/回归测试；Tauri 壳编译包含在内。本次运行将 `TEMP/TMP/TMPDIR` 指向工作区 `target/test-tmp`，避免受限 Windows 环境的用户 Temp 目录 ACL 影响测试夹具。
  - core-model：0；app-core：10（设置局部更新与颜色/字号校验；真实 SQLite 双源曲目坏主源自动切换；文件夹边界；真实回环 WebDAV 扫描把音频与同目录 LRC 经存储层、Lofty 解析、暂存提交写入 SQLite，并验证第二次增量对未变无歌词音频零 GET/HEAD；注入式 WebDAV 存储下的实际 AppCore 同步往返：设置 LWW、稳定 ID 歌单改名与远端新增、缺失成员安全跳过、删除墓碑上传并在下一轮仍生效；收藏/最近/播放次数最大值的精确回写、不重复累加，以及默认音源 LWW 设置与显式清除；实际 10 秒 WAV 播放中暂停后 live add-next / move / remove other / remove current / clear，并验证手动 Shuffle-Next 选择不同逻辑槽位、Previous 沿历史回到原曲；乱序顺序为完整无重复排列、当前曲固定首位、引擎相对槽位能映射回原逻辑索引；真实虚拟声卡渲染下 A→B 完整一轮自然停止后 Repeat-All 从首曲重启，再切 Repeat-One 仅重开当前曲并在其曲末重启）。
  - audio-engine：14（合成 WAV、纯 Rust `flacenc` 现场编码的真实 FLAC、纯 Rust `opus-rs` 现场编码并由 Symphonia 解复用 Ogg 后解码的真实 Opus、miniaudio 公共领域真实 48 kHz 双声道 Ogg Vorbis、纯 Rust `rusty_aac` 现场编码的真实 ADTS AAC-LC、纯 Rust `rusty_mp3` 现场编码的真实 MPEG-1 Layer III、纯 Rust `alac-encoder` 现场编码并封装为 M4A 的真实 ALAC 均输出到虚拟声卡；暂停/恢复、越界队列索引、曲目边界连续 PCM、缓冲中精确 seek、ReplayGain 衰减与 Peak 限幅、解码器打开失败与播放中途读取中断时停在 Error 并保留曲目/音源身份与已呈现位置）。
  - library：12（lofty 标签/多歌手/封面/LRC/RG、三类扫描与 `scan_gen` 中断保护、目录边界、多源聚合、歌单/查询/快照）。
  - storage：43（凭据加解密/篡改/轮换、Range 回环、WebDAV 回环、Quark 回环等）。
  - sync：10（并发合并、412 条件写、重试上限、gzip 往返、凭据信封多设备往返）。
- `cargo build -p sonora-desktop --offline`：退出码 0，链接生成 64 位 Windows 调试程序 `target/debug/sonora.exe`。
- `pnpm build`：`tsc --noEmit` 与 Vite 生产构建成功；产物在 `apps/desktop/dist`。前端子任务另以 jsdom 对生产包做了 99 项交互冒烟，测试脚本为临时文件，不等同于真实 WebView 像素巡检。

构建说明：本机 pnpm 未在 PATH，本次使用 DSH 随附的 Node/pnpm 脚本执行。Cargo 在本环境默认 Schannel 下载失败，验证时用临时回环 registry 代理和独立 Cargo 缓存；这些临时工具与缓存已清理，不属于运行依赖。正常联网环境可直接使用 Cargo。

## 真实验证状态与未完成项

### 原生桌面启动

本自动化环境对 `%APPDATA%` 的写入与 WebView2 建窗报 `Access is denied (os error 5)`。桌面壳现已改为在 setup 中按需创建全部窗口，并支持 `SONORA_DATA_DIR` 覆盖数据目录。以 `SONORA_DATA_DIR=F:\AI work\dsh-work\sonora\.runtime-data` 启动后，后端初始化成功、SQLite 创建了 WAL 曲库，进程持续运行 10 秒未退出；主窗口与歌词窗口构建返回 OS error 5。**因此后端无头启动已验证，原生 IPC 往返、真实透明窗口、鼠标穿透解锁、程序化缩放与实际声卡出声均未完成运行时验收。** 浏览器演示模式也不是 Rust 后端验证。请在普通 Windows 桌面首次运行 `target/debug/sonora.exe` 并检查 `%APPDATA%` 可写与 WebView2 Runtime；便携/受控目录可显式设置 `SONORA_DATA_DIR`。

### 音频引擎（明显未达到完整验收）

当前是自主实现的基础版，不是声明的完整低延迟引擎：

- Symphonia `all-codecs` 支持矩阵与 Opus 独立后端现均完成真实解码夹具：合成 PCM WAV；纯 Rust `flacenc` 编码的真实 FLAC；`testdata/vorbis-public-domain.ogg` 公共领域 Ogg Vorbis；纯 Rust `rusty_aac 2.3.1` 编码的真实 ADTS AAC-LC；纯 Rust `rusty_mp3 1.7.0` 编码的真实 MPEG-1 Layer III；纯 Rust `alac-encoder 0.3.0` 编码并由测试内最小 ISO BMFF/M4A muxer 封装（ftyp/moov/trak/mdia/minf/stbl/alac magic cookie/mdat、stts/stsc/stsz/stco）的真实 ALAC；纯 Rust `opus-rs 0.1.42` 编码并 mux 成 Ogg Opus 的真实容器，Symphonia 负责 Ogg 解复用、`opus-rs` 负责 Opus 解码。Opus 源内嵌于 `crates/audio-engine/vendor/opus-rs`（BSD-3-Clause，保留 COPYING），无 C/FFI、默认 `std+heap` 无外部 crate 依赖。`rusty_aac`、`rusty_mp3`（Apache-2.0）与 `alac-encoder`（Apache-2.0 OR MIT），保留各自许可证，仅为 dev-dependencies，存放于 `vendor-dev`，不进入播放器运行依赖。各夹具已证明可经引擎输出有限、幅度有效的 PCM；定位 seek 的 codec delay/pre-skip 边界、真实硬件与多声道/24-bit 等扩展矩阵仍需专项验收。
- 有真实 `cpal` 输出流构造代码并保活于专属线程；无声卡/构造失败会降级虚拟后端。真实 WASAPI 设备播放和协商格式未测试。
- 回调路径使用固定帧环、原子音量/暂停/RG 开关与不分配输出；欠载计数是原子的。工作线程仍用互禅睡眠处理阻塞，未做实时调度测量。
- 精确 seek 通过 Symphonia `seek` 到目标时间并丢弃输入帧到精确位置；虚拟声卡测试验证了已完全缓冲的曲目从 1 秒处继续出声且位置正确。`next/previous` 由 app-core 逻辑队列重开实现，引擎自身的 next/previous 仍返回类型化错误。新增 `play_queue_from(tracks, start_index, resume_ms)`，供 app-core 自动回退在同一时间戳打开新物理源；原 `play_queue` 保持从 0 开始。
- Gapless 基础已由虚拟声卡测试：两首 WAV 在同一 PCM 流内衔接，曲目边界无静音填充；当前是顺序预打开下一解码器写入同一环，未做独立高水位预填充测量。**没有影子环/等功率交叉淡化**；换源通过 epoch 丢弃旧帧并在目标位置打开新解码器，缓冲延迟可能造成轻微时间偏差。
- ReplayGain 已由虚拟声卡测试：-6 dB 输出明显衰减，+6 dB 且 peak=1.0 被压到单位增益，链路 applied dB 正确；album 模式在 app-core 选取，但尚无独立 album 参数单测。
- **自动回退闭环已接通**：解码器打开失败或播放中途读取返回非 EOF 错误时，引擎停在 Error 并保留曲目/物理音源 ID 与已呈现位置；app-core 将失败源加入本次播放排除集，按显式默认→LAN-First/规格顺序尝试下一在线候选，从保存的 `position_ms` 打开新源，成功后保持逻辑曲目并发布 `player:toast`。端到端单测覆盖坏主源在 0 位置失败→好备用源；另一引擎单测用中途断流的 WAV 字节源验证 Error 身份与位置保留。真实 CDN 瞬态抖动下的重试退避与用户可感知切换平滑度仍待桌面验收。

### 网盘 / NAS 驱动

参考 OpenList v4.2.10 的驱动语义，但纯 Rust 原生实现且未联网验收：

| 通道 | 状态 |
|---|---|
| 本地、已挂载 SMB 目录、WebDAV | 已实现并通过本地/回环测试；真实 WebDAV 服务未用账号验证 |
| 夸克 | Cookie、分页、取链与 Range 有回环单测；真实账号未验 |
| 115 | Cookie/已有 QR token 换票、分页、限速、下载编码已写；真实服务器互通未验，不生成/轮询二维码 |
| 123 | 登录、重登、分页、签名、下载参数已写并有向量/回环；真实账号未验 |
| Google Drive | OAuth refresh、分页、Bearer 媒体 Range 已写；真实 Google 账号未验，不调用 OpenList 在线 Token 中转 |
| 天翼 189PC、移动云盘 139 | 只有描述符、字段与类型化 `AuthRequired`/`UnsupportedCapability`，**没有完整私有登录/列目录/取链/播放** |
| 原生直连 SMB | **未实现 SMB2/3**，返回类型化 `smb_native_not_implemented`；可使用操作系统已挂载目录 |

远程网盘的扫描作业已接通：app-core 按 Provider 能力遍历远程目录，经存储 `open_reader` 读取用户音乐字节，再用 `lofty` 内容探测解析内嵌标签；同目录 `.lrc` 作为独立用户文件读取并随条目暂存。条目批量 staging，成功提交才清理旧代，取消/失败保留活跃曲库；Tauri 同一事件循环发布 `scan:progress`。已用回环 WebDAV 服务端到端验证音频与 sidecar 歌词写入待播放曲库，并在第二次增量中确认：大小与 ETag/修改时间吻合的未变纯音频不需要 GET/HEAD 下载，只提交 touch；存在同目录 `.lrc` 的曲目会重新解析以感知歌词文件修改；变更或缺失指纹的音频仍重新读取标签。Folder/Full/`reread_tags=true` 保持完整重读。真实云盘账号与大规模目录性能尚未验收；天翼/移动等缺少完整驱动的通道由能力声明排除。配置成功并不代表已经可以播放。

### 同步与应用层

- `sonora-sync` 的合并、gzip、条件写和凭据不透明传输测试充分；app-core 已有真实 WebDAV 调用、口令加密信封与凭据导入导出路径。AppCore 集成测试覆盖：启用同步、加密保存 WebDAV 密码后经可注入 `RemoteStore` 上传 `settings.json`/`user_state.json`，关闭的曲库快照不上传；另一设备以较新时间戳改主题后，本地 JSON 设置采用该字段赢家并保留无关字段；另一设备修改本地歌单名称/描述并新增稳定 ID 歌单，再同步后 SQLite 中保留原 ID、名称、修订号，新歌单以原 ID 创建，远端引用但本机不存在的曲目成员被安全跳过；本机删除该歌单后墓碑写入本地文件并上传，下一次合并不会复活。真实 WebDAV HTTP 传输由 sync 的 10 项测试覆盖，两条路径在 AppCore 编排处合并验证。UI 已补 WebDAV 密码与同步口令输入。
- app-core 的播放队列、收藏、记录播放、音源列表、LAN-First 排序和记忆首选项已接。**实时队列编辑已接通**：playing/paused/loading 时追加末尾、插入下一曲、移动、移除或清空会按编辑后的逻辑队列在当前曲目与时间戳重建引擎序列；移除当前曲目会从原槽位下一首（或新的末曲）开头继续，保持原暂停状态；清空会停止引擎。AppCore 以 `engine_order` 把引擎相对槽位映射回原逻辑队列索引，并用 `logical_current_index` 避免异步重开窗口中的随机选曲竞态。乱序模式起播时生成“当前曲首位 + 其余槽位为无重复随机排列”的真实引擎曲目序列，因此 **Gapless 自动前进也沿乱序顺序播放**；状态泵观察逻辑槽位变化并把自动跳转压入历史，Previous 可沿历史回退。手动 Shuffle-Next 会从当前槽位之外重新随机选择并压入历史。**曲末自动 Repeat-One / Repeat-All 已接通**：自然停止保留的曲目身份与末端位置触发重开，Repeat-One 重开当前曲；顺序 Repeat-All 从队列首曲开始，乱序 Repeat-All 随机抽取新起点并清空上轮历史。运行中切换 shuffle/repeat 会按当前曲目/时间即时重建引擎顺序并保持暂停状态。**跨轮重启由应用状态泵触发，存在约一个事件周期的间隔，不是引擎工作线程内的连续无缝无限循环；该间隙与真实桌面泵频率仍需实测优化。**
- 同步写回播放器用户态已覆盖本机可映射曲目的收藏、最近播放、播放次数精确最大值、默认音源 LWW 设置/显式清除、整库快照以及上述歌单/墓碑。播放次数走独立的 `set_play_stats` 精确写回，重复同步不会累加。默认音源只读取显式 `preferred_source_override`，其 LWW 时间戳保存在应用数据目录的 `sync_preferred_sources.json`；远端引用但本机尚未出现的物理源会保留其获胜时间戳，待后续源出现再应用。歌单删除墓碑同样存在应用数据目录的独立 JSON，跨设备缺少曲目时该成员会被跳过，待该曲目在另一设备存在后由新的歌单修订重新同步。
- 播放器状态泵约 10 Hz；歌词前端自行平滑外推。实时信号链的 ReplayGain applied 值在部分状态更新时可能滞后。

### 前端

主界面、设置、提供者弹窗、列表/网格、筛选、歌单、Dock、队列抽屉、多源切换、信号链浮层、沉浸歌词、独立歌词页七种风格、五个手柄、尺寸胶囊和锁定胶囊均已实现并构建。窄屏抽屉为实底渐变。未发现缓存筛选、缓存进度层或灯带组件。真实 Tauri 透明窗口内的字体自动缩放、OS 穿透和视觉像素效果仍需桌面端验收。

## 运行与复验

```powershell
cd "F:\AI work\dsh-work\source"
cargo check --workspace
$env:TEMP = "$PWD\target\test-tmp"; New-Item -ItemType Directory -Force $env:TEMP | Out-Null
cargo test --workspace
cargo build -p sonora-desktop
$env:SONORA_DATA_DIR = "$PWD\.runtime-data"   # 可选：便携/受控数据目录
.\target\debug\sonora.exe

cd apps\desktop
pnpm build
pnpm dev   # 浏览器演示模式：使用 DemoAdapter，非 Rust IPC
```

没有创建 Git 提交。临时构建缓存、探测 crate、代理脚本与启动日志已从项目源码树清理；构建产物和依赖锁文件保留。
