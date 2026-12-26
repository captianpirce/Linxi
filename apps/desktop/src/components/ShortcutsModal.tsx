import { useAppStore } from '../store/useAppStore';
import { useI18n } from '../lib/i18n';
import { Modal } from './ui';

export function ShortcutsModal() {
  const { tx } = useI18n();
  const open = useAppStore((s) => s.shortcutsModalOpen);
  const setOpen = useAppStore((s) => s.setShortcutsModalOpen);
  if (!open) return null;

  const groups = [
    {
      title: tx('播放控制', 'Playback', '再生操作'),
      rows: [
        ['Space', tx('播放 / 暂停', 'Play / Pause', '再生 / 一時停止')],
        ['← / →', tx('快退 / 快进 5 秒', 'Seek -5s / +5s', '5秒戻し / 送り')],
        ['Shift + ← / →', tx('上一首 / 下一首', 'Previous / Next Track', '前の曲 / 次の曲')],
        ['↑ / ↓', tx('音量 +5% / -5%', 'Volume +5% / -5%', '音量 +5% / -5%')],
        ['M', tx('静音 / 取消静音', 'Mute / Unmute', 'ミュート切替')],
      ],
    },
    {
      title: tx('界面与效率', 'Interface & Navigation', '画面と操作'),
      rows: [
        ['Ctrl / ⌘ + K', tx('打开命令面板与快速跳转', 'Command Palette & Quick Jump', 'コマンドパレット')],
        ['F', tx('进入 / 退出沉浸歌词', 'Toggle Immersive Lyrics', '没入歌詞切替')],
        ['L', tx('开启 / 关闭桌面歌词', 'Toggle Desktop Lyrics', 'デスクトップ歌詞切替')],
        ['Mouse 4 / 5', tx('后退 / 前进页面', 'History Back / Forward', '戻る / 進む')],
        ['?', tx('打开本快捷键指南', 'Show Shortcuts Guide', 'ショートカット一覧')],
        ['Esc', tx('关闭弹窗 / 退出沉浸页 / 清除多选', 'Close Overlay / Clear Selection', '閉じる / 選択解除')],
      ],
    },
    {
      title: tx('曲目列表多选', 'Track Multi-Select', 'リスト複数選択'),
      rows: [
        ['Ctrl / ⌘ + Click', tx('切换单行选中状态', 'Toggle track selection', '曲を選択/解除')],
        ['Shift + Click', tx('连续区间多选', 'Select range of tracks', '範囲を選択')],
        ['Right Click', tx('打开曲目 / 批量操作菜单', 'Open context / batch menu', 'コンテキストメニュー')],
      ],
    },
  ];

  return (
    <Modal
      open={open}
      onClose={() => setOpen(false)}
      title={tx('键盘快捷键一览', 'Keyboard Shortcuts', 'キーボードショートカット')}
      subtitle={tx('不离开键盘也能流畅掌控播放与曲库', 'Control playback and navigation without leaving the keyboard', 'キーボードだけで快適に操作')}
      size="md"
    >
      <div className="shortcuts-grid">
        {groups.map((group) => (
          <section key={group.title} className="shortcuts-group">
            <h4>{group.title}</h4>
            <div className="shortcuts-rows">
              {group.rows.map(([key, label]) => (
                <div key={key} className="shortcuts-row">
                  <kbd>{key}</kbd>
                  <span>{label}</span>
                </div>
              ))}
            </div>
          </section>
        ))}
      </div>
    </Modal>
  );
}
