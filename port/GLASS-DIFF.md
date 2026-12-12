# 参照镜像差异清单：skyward-plq110-v0.5.32-glass.img

参照是一张**别人的 Skyward 0.5.32（17 系列 pudding 线）PLQ110 镜像**，不是 stock。
本清单只记录“glass 有、up-full 没有（或更简）”的差异；反方向的差异（up-full 多出来的
15 语言、应用管理/镜像备份/OTG 等）不在此列。

## 镜像本身

| | glass | up-full（control 版） |
|---|---|---|
| 版本 | 0.5.32（pudding 线） | 0.6.0-ossi（Ace 6 移植树） |
| ramdisk | 84,918,700 B | 86,844,626 B |
| `system/bin/recovery` | 12,249,248 B | 20,874,096 B |
| 语言 | 3（简/繁/英） | 15 |
| init.rc | 保留 stock 的 `phoenix_recovery`（enabled） | 把 `phoenix_recovery` 置 `disabled`，由 Skyward 接管 |
| MTP rc | 旧版（mtp,adb 一起） | 新版（单独 MTP、adb 关闭时的绑定规则） |
| 字体 | MiSans、KirkMono、**NotoColorEmoji、NotoColorEmojiFlags、OFL** | 只有 MiSans、KirkMono |

## 差异（按可移植性排序）

1. **emoji 彩色字体与渲染**（最大一项，已补：见 ROOT-PORT 的「emoji 彩色字体与渲染」）
   - glass ramdisk 带 `skyward/NotoColorEmoji.ttf`（2,992,136 B）、`skyward/NotoColorEmojiFlags.ttf`（872,756 B）、
     `skyward/NotoColorEmoji-OFL.txt`；二进制里有 `Noto Color Emoji`、`emoji`、`/vendor/fonts/NotoColorEmoji.ttf`、
     `The full licence is at /skyward/NotoColorEmoji-OFL.txt` 等字样。
   - up-full 没有 `emoji.rs`、没有这两个字体、没有 emoji 许可页；文字里的 emoji 只会落成缺字。
   - **17 系列 0.5.22 的源码树里已经有整套实现**（`crates/skyward-ui/src/emoji.rs` 699 行、canvas 的
     `emoji_art` 绘制、`resources/fonts/NotoColorEmoji*.ttf` 与许可文件），可以从那里搬。
2. **从 `/sdcard/Download/link.txt` 读链接**（已补）
   - glass：`Take the link from /sdcard/Download/link.txt`、`A link`、`The link was taken from the file`。
   - up-full：下载页只能手输网址，没有这条。
   - 0.5.22 源码里有 `Action::FetchFromFile`（读文件第一行非空行，填进地址框并提示）。
3. **应用管理 / 模块页的搜索**（已补）
   - glass：`Search apps`、`Search modules`、`apps; type a name or package`、`modules; type a name or folder`、
     `No apps in the data partition` 等。
   - up-full：只有全局 Search 页（搜页面），应用列表与模块列表本身没有搜索框。
   - 0.5.22 源码有 `SearchScope::Apps/Modules` 与对应页面。
4. **控制中心长按进编辑**（已补）
   - glass：`Hold here to choose tiles`、`Pick a few from below`、`Add a tile`、`Every tile is on the sheet`。
   - up-full：靠亮度条右侧「编辑」进入，没有长按磁贴区这个入口；添加磁贴的文案是「Add tiles」。
   - 0.5.22 的 `app/draw.rs` 在磁贴区画了这句提示，长按磁贴区进入编辑。
5. **文件服务选文件夹**（已补：见 ROOT-PORT 同名一节）
   - glass：文件管理页有 `Serve this folder`（挑一个文件夹给无线传输用）。
   - up-full：`Screen::Serve` 用文本框填路径，没有从文件管理器挑文件夹的入口。
6. **文件管理器的 U 盘快捷动作**（已补：见 ROOT-PORT 同名一节）
   - glass：`Copy to drive`、`Move to drive`、`Copy to phone`、`Move to phone`。
   - up-full：复制/移动是剪贴板 + 粘贴（可以粘贴到 `/mnt/usb`），但没有这两个一键动作与文案。
7. **其它小差异**（先记下，未排期）
   - glass 的 `install a security update`、`Choose a nearby network`、`Screen size`、`Rescue mode` 等文案，
     要先确认 up-full 是否已有等价入口再决定补不补。
   - glass 的 init.rc/MTP rc 比 up-full 旧，**不往回搬**。

## 说明

- 这些结论来自：glass 镜像的 ramdisk 文件表（`skyward-pack list`）、两份二进制的字符串差、
  init.rc / skyward-mtp.rc 的实际 diff，以及 17 系列 0.5.22 源码里的对应实现。
- 二进制字符串差只作为线索：up-full 是 15 语言的拼接文本，很多英文标签在 glass 侧“独有”只是拼接方式不同，
  已按“功能是否存在”人工核对过。
