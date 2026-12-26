聆汐 · Linxi v0.1.0
====================

桌面音乐播放器（Tauri v2 + Rust + React/TypeScript/Tailwind）。

从源码构建：
  cd apps/desktop
  pnpm install
  pnpm build
  cd ../..
  cargo build -p sonora-desktop --release

前端命令统一使用 pnpm（pnpm install / pnpm build / pnpm dev）。
内部 crate 与可执行文件名保留 sonora 标识以兼容已保存的曲库、设置和
OS 凭据保险库；用户界面产品名为「聆汐 · Linxi」。
