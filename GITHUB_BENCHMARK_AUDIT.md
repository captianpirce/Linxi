# 聆汐 · Linxi — GitHub 标杆项目源码级对比与改进报告

> 审计范围：`f:\AI work\dsh-work\source`（基于含 `PATCH_NOTES.md` 10 项补丁的最新源码树）  
> 严格保留红线：纯 Rust 解码（Symphonia + cpal）、在线刮削默认关闭且不写回远端文件、无缓冲分片展示、无动感灯带、三类顶层存储（本地文件 / 家庭 NAS / 7 通道网盘）。

## 一、GitHub 标杆项目横向对比

| 标杆项目 | 核心技术亮点 | Linxi 现状差距 | 本轮已落地改进 |
| --- | --- | --- | --- |
| **[basharovV/musicat](https://github.com/basharovV/musicat)** | Symphonia + cpal 原生无缝播放、精确时间轴 | 切歌 Gapless 后未重置 `position_ms` 基准；线性重采样音质一般 | 新增 `track_base_consumed` 精确锚点；升级为 **4 点 Catmull-Rom 三次 Hermite 重采样** |
| **[larevuegeek/rustmusic-desktop](https://github.com/larevuegeek/rustmusic-desktop)** | Hi-Res 无损、高质量重采样、系统媒体键 | 缺乏 DSP 零分配缓冲；设备热插拔断流无自动重建；无全局硬件媒体键 | `feed_pcm` 引入复用 `dsp_scratch`；`stream_lost` 断流自动重建 `cpal` 输出；Win32 `RegisterHotKey` 支持媒体键 |
| **[M0Rf30/aulos](https://github.com/M0Rf30/aulos)** | 轻量化 Rust 原生音频栈与稳健构建 | Release 构建未开启体积/LTO 优化 | 配置 `[profile.release]`：`opt-level = "s"`、`lto = "thin"`、`codegen-units = 1`、`strip = true` |
| **[OpenListTeam/OpenList](https://github.com/OpenListTeam/OpenList)** | 多网盘统一 Range 流式与抗限流 | 512 KiB/2 MiB 分块偏小；429/5xx 无指数退避和 `Retry-After` 解析 | 升级至 **1 MiB / 4 MiB** 有界窗口，解析 `Retry-After` 并加入有界指数退避 |
| **[amll-dev/applemusic-like-lyrics](https://github.com/amll-dev/applemusic-like-lyrics)** / **[SPlayer-Next](https://github.com/SPlayer-Dev/SPlayer-Next)** | 流畅歌词交互、手势滚动防抢夺、容错 LRC | 手动滚轮查看歌词时会被 200ms 定时居中抢回；不支持冒号毫秒时间戳 `[mm:ss:xx]` | 加入 3.5s 手动滚动保护 + `✦ 回到当前句` 悬浮按钮；支持 `[mm:ss:xx]` / `[mm:ss:xxx]` 非标时间戳 |
| **[jeffvli/feishin](https://github.com/jeffvli/feishin)** | 自托管多源体验与媒体会话集成 | 最小化/后台时硬件媒体键不可响应 | `linxi-media-keys` 后台线程全局捕获播放/暂停、上/下一首、停止键并实时推送 `player:state` |

## 二、本轮核心代码变更文件清单

1. **纯 Rust 音频引擎**：[crates/audio-engine/src/lib.rs](crates/audio-engine/src/lib.rs)、[crates/audio-engine/src/tests.rs](crates/audio-engine/src/tests.rs)
   - `StereoResampler`：1 阶线性插值 → 4 点 Catmull-Rom 三次 Hermite 插值（同采样率保持直通零开销）。
   - `DecoderState.dsp_scratch`：消除 DSP 启用时每个解码包的临时 `Vec` 堆分配与 `reverse()`。
   - `Shared.track_base_consumed`：Gapless 无间隙自动切歌时将第二首 `position_ms` 精确归零，同时不丢弃前一首在环形缓冲中尚未播完的尾巴样本。
   - `Shared.stream_lost` / `AudioEngine::is_stream_lost()`：配合 [crates/app-core/src/playback.rs](crates/app-core/src/playback.rs) 实现设备断开/切换时无感重建输出流。
   - 新增单测：`catmull_rom_resampler_preserves_continuity_and_length`、`gapless_advance_resets_position_for_second_track`。

2. **网盘/NAS Range 流式抗抖动**：[crates/storage/src/http_range.rs](crates/storage/src/http_range.rs)
   - 默认窗口 `preferred_chunk_size = 1 MiB`、`max_buffer_bytes = 4 MiB`，减少 24-bit/96 kHz FLAC 请求往返。
   - 新增 `Retry-After` 秒级头解析（限幅 100–5000 ms）与有界指数退避（120 ms 起，上限 2000 ms）。

3. **歌词解析与沉浸交互**：[crates/library/src/lrc.rs](crates/library/src/lrc.rs)、[apps/desktop/src/components/ImmersiveLyrics.tsx](apps/desktop/src/components/ImmersiveLyrics.tsx)、[apps/desktop/src/index.css](apps/desktop/src/index.css)
   - 兼容 `[mm:ss:xx]`（centiseconds）与 `[mm:ss:xxx]`（milliseconds）冒号毫秒时间戳（同时保留标准 `hh:mm:ss.xx`）。
   - 沉浸歌词增加手动滚动保护（`wheel`/`touchmove` 挂起自动居中 3.5 秒）与 `✦ 回到当前句` 悬浮按钮。

4. **Windows 全局硬件媒体键**：[apps/desktop/src-tauri/src/lib.rs](apps/desktop/src-tauri/src/lib.rs)
   - 新增零外部依赖 `win_media` 模块（Win32 `RegisterHotKey` + `GetMessageW`），注册 `VK_MEDIA_PLAY_PAUSE` / `NEXT` / `PREV` / `STOP`（最小化/托盘态同样生效）。

5. **构建瘦身与红线守卫**：[Cargo.toml](Cargo.toml)、[crates/metadata-scraper/src/lib.rs](crates/metadata-scraper/src/lib.rs)
   - 启用 `[profile.release]`：`opt-level = "s"`、`lto = "thin"`、`codegen-units = 1`、`strip = true`。
   - 新增 `default_config_is_strictly_disabled` 单元测试，守卫在线刮削默认严格关闭红线。

---

## 三、Round 2 — UI、交互逻辑、主题与全栈 Bug 深度审查及落地改进

### 1. 标杆对比新增洞察（Feishin / YesPlayMusic / SPlayer-Next / Musicat / Dopamine）

| 维度 | 标杆做法 | Linxi 原问题 | 本轮已落地改进 |
| --- | --- | --- | --- |
| **曲目右键菜单** | 全功能桌面级右键上下文菜单 | 右键唤起浏览器默认菜单，无「下一首播放 / 查看歌手 / 复制信息」 | [TrackList.tsx](apps/desktop/src/components/TrackList.tsx) 新增 Portal 主题化 `TrackContextMenu`（列表与网格双视图均支持，含边界防溢出、Esc/外部点击关闭、中英日三语） |
| **队列交互体验** | 拖拽重排 + 打开自动定位当前曲 + 滚轮调音 | 仅支持上下小按钮微调，打开不定位，音量区不支持滚轮 | [PlayerDock.tsx](apps/desktop/src/components/PlayerDock.tsx) 新增 `GripVertical` HTML5 拖拽重排、打开自动平滑滚动至当前曲、`.dock-volume` 滚轮 ±4% 调音（上滚自动解除静音） |
| **全局快捷键与鼠标键** | 覆盖播放/切歌/音量/静音/全屏/前进后退 | `ArrowUp/Down`、`M`、`F`、`Shift+←/→` 及鼠标侧键 3/4 缺失 | [App.tsx](apps/desktop/src/App.tsx) 补齐全部桌面高频快捷键与鼠标侧键前进/后退 |
| **主题与品牌一致性** | 所有入口统一默认主题色与品牌徽章 | `TopBar` 浅/深预览骨架条不可见；默认强调色回退硬编码 `#2f7cf6`；`BootScreen` 残留旧蓝波浪 SVG | 修复骨架条选择器、回退至当前世界主题 `defaultAccent`、`BootScreen` 统一升级为四芒星徽章 |

### 2. 本轮修复的真实代码 Bug 清单

1. **P1 · 沉浸歌词页内全局快捷键全部失效**：[App.tsx](apps/desktop/src/App.tsx) 中 `hasBlockingOverlayOpen()` 匹配了 `[role="dialog"][aria-modal="true"]`，误把外层 `.immersive` 当作阻断弹窗，导致打开沉浸歌词后 `Esc`/`Space`/`←`/`→`/`L` 全部被吞掉。已排除 `:not(.immersive)` 并放行弹窗/右键菜单精确拦截。
2. **P1 · 沉浸歌词页顶部拖拽与双击最大化失效**：[ImmersiveLyrics.tsx](apps/desktop/src/components/ImmersiveLyrics.tsx) 的 `onMouseDown`/`onDoubleClick` 使用 `closest('..., [role="dialog"]')`，因外层 `.immersive` 自身带 `role="dialog"` 导致拖拽完全无效；且风格/音源弹层缺少 `Esc` 关闭。已收窄选择器至 `.imm-style-popover, .imm-source-pop` 并补齐 `Esc` 拦截关闭。
3. **P1 · Tauri 同步 IPC 命令在主线程阻塞 SQLite/Mutex**：[playback_commands.rs](apps/desktop/src-tauri/src/playback_commands.rs) 中 `queue_get`/`queue_remove`/`queue_move`/`queue_clear`/`player_get_sources`/`player_set_preferred_source` 已全部改为 `async fn` + `spawn_blocking`。
4. **P2 · `TopBar` 主题模式预览骨架条不可见**：[TopBar.tsx](apps/desktop/src/components/TopBar.tsx) 内使用了 `<span>` 而 CSS 样式匹配 `.theme-mode-preview-main b`，已修正为 `<b />`。
5. **P2 · Store 状态一致性缺陷**：[useAppStore.ts](apps/desktop/src/store/useAppStore.ts) 的 `init()` 启动时同步拉取播放队列并预载恢复曲目的歌词；`toggleFavorite` 补齐 `searchResults`/`artistDetail`/`genreDetail`/`folderDetail` 视图查表，修正兜底 Toast 标题为 `聆汐 · Linxi`，移除重复条件判断。
6. **P2 · 全工作区 8 个 Rust Crate Clippy 告警清零**：修复 `lib.rs`（`unused_must_use`、`unnecessary_sort_by`、`needless_return`）、`core-model`（`derivable_impls`）、`audio-engine`（`manual_slice_fill`、`field_reassign_with_default`、`large_enum_variant` 装箱 `Box<Command>`）、`app-core` & `library`（`as_chunks`、`io::Error::other`、`matches!`、类型别名、`needless_question_mark`）、`storage`（`ok_or`、`is_multiple_of`、`as_chunks`、分页循环简化、`vault` 借用/生命周期清理、`webdav` `?`）、`sync`（标注 `too_many_arguments`）。*(保留第三方 `vendor/opus-rs` 原样不动。)*

---

## 四、Round 3 — 网盘与 NAS 连接、扫码轮询及令牌续期专项审查与修复

1. **P0 · 令牌刷新与 Cookie 轮换仅留在内存中，重启/2 小时后永久失效**：
   - 新增 `SecretUpdateCallback`（[providers/mod.rs](crates/storage/src/providers/mod.rs)、[storage/src/lib.rs](crates/storage/src/lib.rs)），为 `Pan115OpenClient`、`Pan115Client`、`QuarkClient`、`Pan123Client`、`GoogleDriveClient` 全部接入 `.with_secret_callback(...)`。
   - `AppCore.vault` 升级为 `Arc<Mutex<CredentialVault>>`，新增 `providers_merge_secret` 与 `secret_callback`，并将回调接入检测、列目录、扫描与播放全链路。
   - `Pan115OpenClient::DEFAULT_OPEN_UA` 从旧名称更新为 `Linxi/0.1 (115Open)`。
2. **P0 · 更新单个凭据会覆盖清空其他凭据**：
   - 修复 [catalog.rs](crates/app-core/src/catalog.rs) 中 `providers_update` 与 `providers_save_secret` 的整表覆盖缺陷，改为先读取保险库旧字典再合并非空字段写回（附单测 `providers_update_merges_partial_secrets_without_wiping_existing_keys`）。
3. **P1 · 6 个网络/系统对话框 Tauri 命令在主线程同步阻塞（含 115 长轮询冻结窗口）**：
   - [lib.rs](apps/desktop/src-tauri/src/lib.rs) 将 `providers_check`、`providers_check_all`、`providers_auth_begin`、`providers_auth_poll`、`providers_list_dirs`、`system_pick_folder` 全部改为 `async fn` + `spawn_blocking`。
   - `QrSession` 新增 `created_at` 并在加锁时自动清理超过 5 分钟的过期会话；`providers_check_all` 改为并发分组检测（每组 6 路）。
4. **P1 · WebDAV 重定向兼容与跨域防凭据泄漏**：
   - [webdav.rs](crates/storage/src/webdav.rs) 支持最多 3 跳 `301/302/307/308`：`PROPFIND/PUT` 仅允许同源重定向；`GET/HEAD` 跨域重定向时强制剥离 `Authorization`（兼容 OpenList 302 CDN 直链且零泄漏），附单测。
   - 修复 [quark.rs](crates/storage/src/providers/quark.rs) `check_connection()` 硬编码 `"0"` 而忽略自定义 `root_id` 的缺陷。
5. **P1 · 前端扫码轮询与模式表单缺陷**：
   - [ProviderModal.tsx](apps/desktop/src/components/ProviderModal.tsx)：补齐 115 `open_token` 模式缺失的 `access_token` / `refresh_token` 输入框；按模式显隐 `client_id` 并提升 `qrcode_source` 至基础栏；修复 `qrStatus` 放入轮询依赖导致 `waiting → scanned` 反复重建定时器的问题；新增 180s 倒计时与 10 次连续网络错误熔断；修复 `open_qr` 成功 Toast 文案；增加「检测连接」加载状态与内联结果。
   - [FolderPickerModal.tsx](apps/desktop/src/components/FolderPickerModal.tsx)：加入 `reqSeqRef` 防目录竞态乱序与 `smb://` 自动转 UNC。
   - [useAppStore.ts](apps/desktop/src/store/useAppStore.ts)：细化 `checkProvider` / `checkAllProviders` 的在线 / 需重新授权 / 离线状态提示与错误码。


---

## 五、Round 4 — 对标 `chen8945/QMediaSync` 与 `OpenListTeam/115-sdk-go` 的 115 Open 多应用接口与协议修复

1. **P0 · 修复 PKCE `code_challenge` 编码格式不匹配**：
   - 对照 `chen8945/QMediaSync`（`backend/internal/v115/openapi/utils.go`）与 `OpenListTeam/115-sdk-go`（`auth.go`）：115 Open 要求 `code_challenge = base64.StdEncoding(sha256(code_verifier))`（带 `=` 填充的标准 Base64），而非 `URL_SAFE_NO_PAD`。
   - [pan115_open.rs](crates/storage/src/providers/pan115_open.rs) 已修复 `generate_pkce()` 为 64 位字母数字 `verifier` + 标准 Base64 `challenge`（44 字符含 `=`）。
2. **P1 · 精确区分 115 Open 错误码、限流退避与账户信息接口**：
   - 严格区分可续期访问令牌错误（`40140124` / `40140125` / `40140126`）、刷新令牌彻底失效（`40140114` / `40140115` / `40140116` / `40140119` / `40140120`）、暂时失败保留凭据（`40140121` / `40140117`）以及频控（`770004` / `406` / `590075`，退避 600 ms 自动重试 1 次）。
   - 兼容 `"data": []` 空数组响应；`page_size` 上限提升至 `1150`（对齐 OpenList `115_open`）；新增 `Pan115OpenClient::user_info()`（`GET /open/user/info`）；补充 3 项单元测试。
3. **P1 · 内置 18 个 115 Open 应用接口多选切换（无第三方中转）**：
   - [descriptors.rs](crates/storage/src/descriptors.rs) 与 [src-tauri/src/lib.rs](apps/desktop/src-tauri/src/lib.rs) 默认使用 `100197849`（QMediaSync），开箱即用。
   - [ProviderModal.tsx](apps/desktop/src/components/ProviderModal.tsx) 与 [index.css](apps/desktop/src/index.css) 新增精选推荐（QMediaSync / OpenList / MoviePilot-115 / CloudDrive / 媒体播放器）+ 可搜索全部 18 个内置应用 + 自定义 APP ID 选择器，切换应用时自动清空旧二维码会话。

---

## 第五轮：UI / 交互 / 功能 / 主题 / 音频抗爆音 全面对标与修复

### 多项目横向对标矩阵

| 维度 | 对标项目 | 标杆做法 | 聆汐（Linxi）本轮落地 |
| :--- | :--- | :--- | :--- |
| **音频防爆音 / DSP** | `fooyin` / `Strawberry` / `Musicat` | 暂停/恢复/静音斜坡防爆音；立体声奇偶分块保分离度 | 修复 `dsp.rs` 奇偶边界声道坍缩 Bug；`audio-engine/src/lib.rs` 增加无锁 `gain_smooth_bits` ~5ms 平滑斜坡；新增 2 个单元测试 |
| **封面动态取色** | `YesPlayMusic` / `applemusic-like-lyrics` | 从专辑封面实时提取主色/辅色驱动沉浸背景 | 新增 `coverColor.ts`（24×24 离屏 canvas + LRU 缓存），联动 `ImmersiveLyrics` 与 TopBar 氛围微光快捷开关 |
| **歌词偏移与工具栏** | `SPlayer` / `BetterLyrics` / `lx-music-desktop` | 歌词时间轴微调（±0.5s）、译文开关、字号快捷缩放、跨窗同步 | 新增 `lyricOffset.ts`（仅存 `localStorage`，零写回源文件）；沉浸页新增微调工具条；桌面歌词跨窗同步偏移与中英日完整本地化 |
| **睡眠定时** | `YesPlayMusic` / `SPlayer` | 预设分钟 + 播完当前曲目 + 末尾淡出 | `useAppStore.ts` + `PlayerDock.tsx` 新增睡眠定时（15/30/45/60/自定义/播完本曲），最后 10s 柔和淡出后恢复原音量 |
| **快捷命令与引导** | `Feishin` / `Dopamine` | `Ctrl+K` 全局检索/动作面板与 `?` 快捷键一览 | 新增 `CommandPalette.tsx` 与 `ShortcutsModal.tsx`，支持曲目/专辑/歌手/歌单/8 大主题/快捷操作键盘直达 |
| **多选批量 & 浏览体验** | `Feishin` / `fooyin` / `Musicat` | `Ctrl`/`Shift` 多选批量操作；卡片悬浮直接播放；页内即时筛选 | `TrackList.tsx` 新增多选与底部浮动批量条；`CollectionViews.tsx` 4 个视图新增即时筛选与专辑/歌手卡片一键直播（合规 `role="button"`）；补齐 `CollectionViews`/`Overlays` 中英日三语 |
| **主题世界与对比度** | `Feishin` / `YesPlayMusic` | 多套差异化主题与浅色背景可读性保障 | 6 → **8 大概念世界**（新增深色「琥珀黑胶」`amber_vinyl`、浅色「青岚雾雨」`jade_mist` 原创矢量插画/徽章/纹样）；加深浅色主题 `--text-3` 提升 WCAG AA 对比度；补齐强调色三语标签 |

### 本轮修复与新增文件清单
- **Rust 音频内核**：
  - [dsp.rs](crates/audio-engine/src/dsp.rs)：修复 `process_interleaved` 奇数分块边界 `*r_slot = 0.5 * (ol + or)` 单声道坍缩缺陷，改为 `*r_slot = or`；新增 `odd_chunk_split_preserves_stereo_separation`。
  - [lib.rs](crates/audio-engine/src/lib.rs)：新增无锁 `gain_smooth_bits: AtomicU32` 与 ~5ms 线性斜坡（暂停清零、恢复渐入、静音/调音平滑过渡，零分配零锁）。
  - [tests.rs](crates/audio-engine/src/tests.rs)：新增 `volume_and_resume_ramp_smoothly`。
- **前端核心与主题**：
  - 新增 [coverColor.ts](apps/desktop/src/lib/coverColor.ts)、[lyricOffset.ts](apps/desktop/src/lib/lyricOffset.ts)、[CommandPalette.tsx](apps/desktop/src/components/CommandPalette.tsx)、[ShortcutsModal.tsx](apps/desktop/src/components/ShortcutsModal.tsx)、[amber_vinyl.svg](apps/desktop/src/assets/themes/amber_vinyl.svg)、[jade_mist.svg](apps/desktop/src/assets/themes/jade_mist.svg)。
  - 更新 [types.ts](apps/desktop/src/types.ts)、[theme.ts](apps/desktop/src/lib/theme.ts)、[StarlineBackdrop.tsx](apps/desktop/src/components/StarlineBackdrop.tsx)、[Sidebar.tsx](apps/desktop/src/components/Sidebar.tsx)、[TopBar.tsx](apps/desktop/src/components/TopBar.tsx)、[SettingsView.tsx](apps/desktop/src/components/SettingsView.tsx)、[ImmersiveLyrics.tsx](apps/desktop/src/components/ImmersiveLyrics.tsx)、[LyricsWindow.tsx](apps/desktop/src/components/LyricsWindow.tsx)、[useAppStore.ts](apps/desktop/src/store/useAppStore.ts)、[PlayerDock.tsx](apps/desktop/src/components/PlayerDock.tsx)、[TrackList.tsx](apps/desktop/src/components/TrackList.tsx)、[CollectionViews.tsx](apps/desktop/src/components/CollectionViews.tsx)、[Overlays.tsx](apps/desktop/src/components/Overlays.tsx)、[App.tsx](apps/desktop/src/App.tsx)、[index.css](apps/desktop/src/index.css)。

### 红线合规复核
- 在线元数据刮削默认关闭（`false`）且绝不写回远端 NAS / 网盘文件 ✅
- 纯 Rust 解码内核（`symphonia + cpal`），无 C/C++ 解码库及切换开关 ✅
- 无缓存分片进度条、角标或筛选选项 ✅
- 无 RGB/LED 动感灯带或桌面歌词顶部灯条 ✅
- 顶层仅「本地文件 / 家庭 NAS / 网盘」三类且网盘完整包含 7 个细分通道 ✅
- 界面语言严格仅限 `zh-CN` / `en-US` / `ja-JP` ✅

---

## 第六轮：系统集成 / 输出设备热切 / 曲目详情 / 拖入导入 / 播放逻辑 修复与对标

### 多项目横向对标矩阵

| 维度 | 对标项目 | 标杆做法 | 聆汐（Linxi）本轮落地 |
| :--- | :--- | :--- | :--- |
| **音频输出设备热切** | `fooyin` / `Strawberry` / `Feishin` | 设置页枚举真实声卡/DAC，热切后在当前进度重建输出流 | `PlaybackSettings.output_device` + `audio-engine::list_output_devices()` / `new_cpal_device()` + `SettingsView` 输出设备选择器与刷新按钮 |
| **冷启动与播放逻辑 Bug** | `fooyin` / `TauonMusicBox` | 启动即应用已存 DSP/RG/设备配置；自然随机切歌不连续重播同曲；>3s 按上一首回到开头 | 修复 `AppCore::open` 冷启动未调用 `apply_settings` Bug；修复 `natural_next` 随机切歌 Bug；补齐 `player_previous` 3 秒重播规则；新增 2 个单元测试 |
| **系统托盘与无报错退出** | `TauonMusicBox` / `Cider` | 托盘异步控制播放（不卡 UI）、开关桌面歌词、动态显示曲目 Tooltip、干净移除托盘图标 | `src-tauri/src/lib.rs` 将托盘播放动作改为 `spawn_blocking`，新增桌面歌词开关项与实时曲目 Tooltip，新增 `clean_exit` 调用 `remove_tray_by_id` 消除退出报错 |
| **曲目属性与多源详情** | `fooyin` / `TauonMusicBox` | 查看完整标签、ReplayGain、物理文件路径与多源规格对比并支持一键复制路径/切源 | 新增 `TrackInfoModal.tsx`，从曲目右键菜单与信号链路浮层「详情」按钮一键唤起 |
| **队列存歌单 / 拖拽排序 / 导出** | `Feishin` / `fooyin` | 播放队列一键存为歌单；歌单行拖拽排序；导出通用 `.m3u8` | `PlayerDock` 队列抽屉新增「存为歌单」内联表单；`TrackList` 歌单模式启用拖拽手柄与落点高亮；`PlaylistViews` 新增 UTF-8 `.m3u8` 导出 |
| **原生拖入导入** | `Amberol` / `TauonMusicBox` / `G4Music` | 拖入本地文件夹或音频文件即自动入库播放/扫描 | `App.tsx` 接入 Tauri `onDragDropEvent` 与 `.drop-overlay` 视觉引导，拖入自动建源并启动增量扫描 |

### 红线合规复核
- 在线元数据刮削默认关闭（`false`）且绝不写回远端 NAS / 网盘文件 ✅
- 纯 Rust 解码内核（`symphonia + cpal`），无 C/C++ 解码库及切换开关 ✅
- 无缓存分片进度条、角标或筛选选项 ✅
- 无 RGB/LED 动感灯带或桌面歌词顶部灯条 ✅
- 顶层仅「本地文件 / 家庭 NAS / 网盘」三类且网盘完整包含 7 个细分通道 ✅
- 界面语言严格仅限 `zh-CN` / `en-US` / `ja-JP` ✅

## Round 7 — 全量架构重构与性能优化

| 重构模块 | 重构前 | 重构后 | 效果与收益 |
| --- | --- | --- | --- |
| **封面自定义协议 (`linxi-art://`)** | 列表/网格封面走 Base64 IPC 序列化传输，大曲库内存与主线程开销高 | 新增 `apps/desktop/src-tauri/src/artwork.rs` 注册异步 URI 协议 `linxi-art://`（Windows: `http://linxi-art.localhost`），`Cover.tsx` 与 `coverColor.ts` 直连协议并带负缓存 | 消除封面 Base64 IPC 开销，支持 `loading="lazy"` + `decoding="async"` 原生流式解码 |
| **前端入口与代码分割** | 单体 `index.js`（约 2.46 MB），静态打入 `DemoAdapter` 与全量弹窗/视图，桌面歌词页加载全部 305 kB CSS | `main.tsx` 动态分流桌面歌词页与主窗口；`api.ts` 改为惰性 Proxy 隔离 `DemoAdapter`；`App.tsx` 使用 `React.lazy` 懒加载 7 个重型视图/弹窗；`vite.config.ts` 增加 `manualChunks` | 入口 JS 降至 **54.05 kB**（gzip 15.84 kB），桌面歌词独立包 **49.46 kB JS + 84.92 kB CSS**（CSS **-72%**），零动态导入警告 |
| **CSS 模块化清理** | `index.css` 单文件 5,263 行（含废弃 `:root[data-design='classic']`） | 拆分为 `apps/desktop/src/styles/{tokens,layout,library,player,immersive,settings,lyrics-window,worlds,overlays}.css` 并移除死样式 | 样式职责清晰，桌面歌词仅加载 `tokens`/`worlds`/`lyrics-window` |
| **SQLite WAL 并发读池** | `AppCore` 外层包裹 `Mutex<Library>`，扫库写入期间阻塞前端列表/歌词查询 | `crates/library` 引入 3 连接 `SQLITE_OPEN_READ_ONLY` WAL 读池并移除 `AppCore` 外层 `Mutex<Library>`，新增 `wal_read_pool_serves_reads_while_write_lock_is_held` 单元测试 | 扫库事务写入与 UI 查询真正并行无阻塞 |
| **Rust 音频引擎模块化** | `crates/audio-engine/src/lib.rs` 单文件 1,238 行 | 拆分为 `resampler.rs`、`output.rs`、`worker.rs` 与精简 `lib.rs` 门面，完整保留无锁 `ringbuf` 与原子 5 ms 音量斜坡 | 22/22 测试通过，实时回调零锁/零分配/零 I/O |
| **Tauri 宿主模块化** | `apps/desktop/src-tauri/src/lib.rs` 单文件 1,741 行 | 拆分为 `win_mem.rs`、`media_keys.rs`、`tray.rs`、`state_pump.rs` 与 `commands/{mod,providers,library,scan_sync,lyrics,settings}.rs` | 命令边界清晰，零编译警告 |
| **前端设置页与 Store 切片** | `SettingsView.tsx`（2,287 行）、`useAppStore.ts`（1,646 行） | 拆分为 `components/settings/*.tsx`（7 分区 + `shared.tsx` + 滚动监听壳）与 Zustand slices（`storeTypes`/`librarySlice`/`playerSlice`/`settingsSlice`/`providerSyncSlice`），移除最后 2 处动态 `import('../lib/theme')` | 可维护性大幅提升，Vite 构建零警告 |
| **事件驱动状态泵 (`Condvar`)** | 固定轮询间隔（`400 / 900 / 1500 ms`），操作响应存在等待延迟 | `AppCore` 新增 `state_notify: (Mutex<u64>, Condvar)`，所有播放/队列变更立即唤醒 `state_pump.rs`；空闲/最小化自动拉长至 `2000–2500 ms` | 操作响应 `<1 ms`，后台静置 CPU 唤醒显著下降 |
| **三语 i18n 补全** | `App.tsx`、`ProvidersSection`、`ScanSyncSection` 残留部分硬编码中文 | 补齐启动页、拖入覆盖层、通道卡片/弹窗与 WebDAV 同步表单三语翻译（严格仅 `zh-CN` / `en-US` / `ja-JP`） | 全站界面三语一致 |

### Round 7 红线合规复核
- 在线元数据刮削默认关闭（`false`）且绝不写回远端 NAS / 网盘文件 ✅
- 纯 Rust 解码内核（`symphonia + cpal`），无 C/C++ 解码库及切换开关 ✅
- 无缓存分片进度条、角标或筛选选项 ✅
- 无 RGB/LED 动感灯带或桌面歌词顶部灯条 ✅
- 顶层仅「本地文件 / 家庭 NAS / 网盘」三类且网盘完整包含 7 个细分通道 ✅
- 界面语言严格仅限 `zh-CN` / `en-US` / `ja-JP` ✅
