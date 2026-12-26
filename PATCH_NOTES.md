# Linxi v0.1.0 已直接落地的 10 项安全定点补丁说明

> 本补丁包基于 `Linxi-v0.1.0-bundle.zip` 中的 `source/` 目录直接修改生成。由于云端沙箱不含 `rustc`/`cargo` 与 Windows 构建环境，请在本地解压覆盖后运行 `cargo test` 与 `pnpm tauri build` 编译新的可执行文件。

## 已应用补丁清单（10 / 10）

1. **纯 Rust 音频引擎真正 `format.seek`（`#1`）**
   - 文件：`crates/audio-engine/src/lib.rs`
   - 改动：`DecoderState` 新增 `initial_pos_ms`；`DecoderState::open` 在 `seek_ms > 0` 时优先执行 `format.seek(SeekMode::Accurate, SeekTo::Time { ... })`，仅在容器不支持 seek 时回退线性跳帧；`update_track_state` 直接使用 `c.initial_pos_ms` 初始化播放时间戳。

2. **修复桌面歌词窗口 `.resizable(false)` 拉伸冲突（`#5`）**
   - 文件：`apps/desktop/src-tauri/src/window.rs`
   - 改动：`ensure_lyrics_window` 将 `.resizable(false)` 改为 `.resizable(true)`，保留 `decorations(false)` 无边框样式，确保 Windows 下回退 `start_resize_dragging` 正常工作。

3. **WebDAV 大快照 `.tmp` + `MOVE` 原子替换（`#8`）**
   - 文件：`crates/sync/src/webdav.rs`
   - 改动：`PutCondition::Any` 场景（如 `library_snapshot.json.gz`）先 `PUT` 写入 `<file>.tmp`，再通过 WebDAV `MOVE`（`Overwrite: T`）原子覆盖目标文件；若远端不支持 `MOVE` 则自动降级为直接 `PUT`。

4. **收紧 Tauri CSP 与关闭 `withGlobalTauri`（`#9`）**
   - 文件：`apps/desktop/src-tauri/tauri.conf.json`
   - 改动：设置 `withGlobalTauri: false`，配置最小权限 `csp` 策略（`default-src 'self'`，允许 `asset:`/`blob:`/`data:` 图片与声明的远端请求）。

5. **修复全局快捷键抢占按钮、菜单与弹窗按键（`#3`）**
   - 文件：`apps/desktop/src/App.tsx`
   - 改动：新增 `isInteractiveTarget`（排除 `button`、`a`、`[role="button"]`、`[role="menuitem"]`、`[role="tab"]` 等）与 `hasBlockingOverlayOpen` 守卫；弹窗/抽屉打开时自动挂起全局播放快捷键。

6. **修复播放失败后卡在 `loading` 状态（`#4`）**
   - 文件：`apps/desktop/src/store/useAppStore.ts`
   - 改动：`playTrack` 在 `catch` 分支先调用 `playerGetState()` 拉取后端真实状态，若再次失败则回退到调用前的 `prevPlayer` 快照。

7. **网盘目录请求竞态防护 + 115 扫码轮询容错 + 数字字段强校验（`#7`、`#10`）**
   - 文件：`apps/desktop/src/components/ProviderModal.tsx`
   - 改动：
     - `loadRemoteDirs` 引入 `dirReqSeqRef` 递增请求号，丢弃过期目录响应；
     - 115 扫码轮询区分真实过期与临时网络波动，网络异常保持 `waiting` 并退避重试（上限 10s）；
     - 为端口、超时、重试、并发等数值输入增加 `Number.isFinite` 与非负校验。

8. **主窗口与桌面歌词窗口包裹 React Error Boundary（`#10`）**
   - 文件：`apps/desktop/src/main.tsx`
   - 改动：新增 `RootErrorBoundary` 包裹主窗口与独立桌面歌词窗口，提供错误详情与一键重载，并将报错前缀从 `Sonora` 改为 `Linxi`。

9. **Modal 弹窗增加 `Tab` / `Shift+Tab` Focus Trap（`#12`）**
   - 文件：`apps/desktop/src/components/ui.tsx`
   - 改动：弹窗内拦截 `Tab` / `Shift+Tab` 并在可聚焦元素间循环，防止键盘焦点逃逸到背景层。

10. **自定义 FPS 草稿态输入 + 浅色次级文字对比度提升 + 品牌名清理（`#12`、`#13`）**
    - 文件：`apps/desktop/src/components/SettingsView.tsx`、`apps/desktop/src/index.css`、`crates/core-model/src/lib.rs`、`crates/app-core/src/catalog.rs`
    - 改动：自定义 FPS 改为字符串草稿态（失焦/回车再校验 15–240）；加深浅色主题 `--text-2`/`--text-3` 提升对比度；清理 `APP_NAME` 与曲库空态文案中的 `Sonora` 残留。
