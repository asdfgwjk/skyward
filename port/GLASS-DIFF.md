# 参照镜像差异清单：skyward-plq110-v0.5.32-glass.img

参照是一张**别人的 Skyward 0.5.32（17 系列 pudding 线）PLQ110 镜像**，不是 stock。
本清单只记录“glass 有、up-full 没有（或更简）”的差异；反方向的差异（up-full 多出来的
15 语言、应用管理/镜像备份/OTG 等）不在此列。

## 镜像本身

| | glass | up-full（control 版） |
|---|---|---|
| 版本 | 0.5.32（pudding 线） | 0.6.1-ossi（Ace 6 移植树） |
| ramdisk | 84,918,700 B | 89,883,066 B |
| `system/bin/recovery` | 12,249,248 B | 21,295,872 B |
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
7. **其它小差异**（已核：都有等价入口，不补）
   - `install a security update` → `texts::install::title::SECURITY_UPDATE`（en.toml:838）；
     `Choose a nearby network` → `texts::wlan::NEARBY`（en.toml:479）；`Screen size` →
     `texts::page::screen_size`（en.toml:771）；`Rescue mode` → `texts::install::title::RESCUE`。
   - glass 的 init.rc/MTP rc 比 up-full 旧，**不往回搬**。

## 0.6.1 复核（2026-12-13）

参照文件与 `/root/a2/compare/glass.img` 是同一份（sha256 `73dc9392…`）；对照对象是
`port/skyward-plq110-0.6.1-ossi.img`（ramdisk 89,883,066 B）。

### 文件表：已经完全一样

两边 ramdisk 解开后路径集合**完全相同**（1252 项），只有 7 个文件不同：

| 文件 | glass | 0.6.1-ossi |
|---|---|---|
| `system/bin/recovery` | 12,249,248 | 21,295,872 |
| `skyward/device.toml` | 11,477 | 19,225 |
| `skyward/system-init` | 1,039,968 | 1,046,360 |
| `system/etc/init/skyward-mtp.rc` | 1,223 | 3,656 |
| `prop.default` | 27,186 | 27,126 |
| `system/etc/init/hw/init.rc` | 22,296 | 22,282 |
| `system/bin/7za` | 3 | 8（都是指向 7zz 的符号链接） |

### 页面：只差一个 Tasks

glass 二进制里的页面名（`Screen` 枚举）：`Request Decrypt Install Choose About Specs Search
Restore Backup BackupJob Tasks ModuleInfo SystemApps DataApp Permissions Editor Relabel TimeZones
Serve Avb SkywardUpdate License FontLicense Erase CantStart Unhandled Rename Clash FileJob Wlan
Password WlanNetwork WlanAdd`。逐项对到 0.6.1，除 **Tasks** 外都有对应
（`Request`=`Unhandled`、`Password`=`WlanPassword`、`DataApp`=`DataApps`/`AppInfo`、`Restore`=`Restore`/`ImageRestore`）。

### 动作：没有缺的能力

`InstallFile/InstallPath/Flash/ReadMounts/ReadModules/ModuleSwitch/ModuleRemove/ModuleInstall/
ReadPartitions/DumpImage/RecordStart/RecordStop/RecordPause/FindImages/RestoreImage/DeleteImage/
BackupKeep/VbmetaRestore/VbmetaFind/ExportLogs/FindBackups/DeleteBackup/StopBackup/ReadUpdate/
StopFetch/KeepTiles/AvbRead/AvbSet/LeaveWlan/CheckUpdate/StopDownload/CheckSkywardUpdate/
MergeInitiated` 在 0.6.1 里都有；0.6.1 还多出应用管理、镜像备份、OTG、布局/壁纸、扫描/导出等。

### 文本：81 条“glass 独有”的英文句子都是措辞

从 glass 二进制抽出 81 条 0.6.1 里搜不到的英文句子（如 `An install, backup or write under way is
cut off…`、`Open the address above in a browser…`、`Sliding to the end keeps the running slot's
vbmeta…`），逐条找 0.6.1 的对应句，都是我们写得更长/更细，不是缺功能。

### 结论：只剩两处，都不是能离线补的“文案/控件”

1. **Tasks 页与后台任务模型**。glass 的任务离开页面后继续（`Each task carries on in its own page;
   this page only leads to them.`、`Under way`、`The last install did not finish` / `The erase
   finished`），Tasks 页是它们的入口（行：`Install script`、`System download`）。0.6.1 在安装、备份、
   写分区进行时**挡住返回**（`texts::toast::back::WAIT*`），所以补这个页要先改导航与安装/备份的状态机，
   且必须真机验。
2. **glass 的 `System download`**：厂商更新服务器，`skyward/device.toml` 里已写明协议未知、抓不到，
   离线补不了。


## 说明

- 这些结论来自：glass 镜像的 ramdisk 文件表（`skyward-pack list`）、两份二进制的字符串差、
  init.rc / skyward-mtp.rc 的实际 diff，以及 17 系列 0.5.22 源码里的对应实现。
- 二进制字符串差只作为线索：up-full 是 15 语言的拼接文本，很多英文标签在 glass 侧“独有”只是拼接方式不同，
  已按“功能是否存在”人工核对过。
