# 移植 Root 安装器（Kinaxie/skyward `974fdf43`）

## 源（已下载）
`/root/a2/kinaxie/skyward-main`

## 状态：五步全部合入，出包完成（未上机）

| 步 | 内容 | 结果 |
|---|---|---|
| 1 | 类型与状态：`KernelSuStatus`/`KmiRow`/`KernelSuStage`/`KernelSuEnd`/`KernelSuJob`/`MagiskStatus`/`ModuleRow`，`State` 字段，`Confirm`/`Action`/`Effect` 新增 | ✅ |
| 2 | 后端：`crates/skyward/src/root.rs`（854 行，含 InstallKernelSu、Latest、Restore、Magisk 全套）与 `modules.rs`（433 行，含 zip 安装 worker） | ✅ |
| 3 | 页面：`Root`（hub）、`KernelSu`、`KernelSuKmi`、`KernelSuModule`、`Magisk`、`Modules`、`ModuleInfo`、`ChooseKo` | ✅ |
| 4 | 自动补丁：更新写完一个 slot 后按 `auto_root` 用已装 root 补丁该 slot，补丁完成才允许重启；`Flash` boot/init_boot 同样处理 | ✅ |
| 5 | 出包：ramdisk 86,581,962 B < 100 MiB；KMI 默认 `android15-6.6`（内核 6.6.163），目标 `init_boot` | ✅ |

## 与源清单的差异

1. `skyward-root::manager()/magisk()` 保持 `Option`（不随包带 APK）。`root.rs` 改为从存储读管理器：
   - `/sdcard/Skyward/KernelSU.apk`、`/sdcard/Download/Skyward/KernelSU.apk`、`/sdcard/Download/KernelSU.apk`
   - Magisk 同理，`Magisk.apk` 三者之一；Magisk 的 boot patcher 本体也从该 APK 解出。
   - 找不到 KernelSU 管理器仍会装 root，只是不写管理器 APK；找不到 Magisk APK 则 Magisk 安装直接报错并说明放哪里。页面注记已写进 15 种语言。
2. `AutoRoot` 未改成枚举，仍用原有的 `usize`（0 无 / 1 KernelSU / 2 Magisk），页面与状态改动更小。
3. 旧的 `Screen::RootModules` 由 `Screen::Modules` 取代；旧 `pages::root_modules_list`、`Action::ToggleModule` 已删除。
4. 模块安装入口在文件页（zip →「安装为模块」），与 Kinaxie 相同；`modules::install` 按已装 root 选 `ksud module install` 或 `magisk --install-module`。
5. `skyward-install/src/image.rs` 恢复 `ramdisk_holds`（探测 `kernelsu.ko`、`.backup/.magisk`），`device_config` 改为共用 `in_ramdisk`。
6. 15 个语言文件新增 `kernel_su`/`magisk`/`modules`/`root` 表与 `local.avb_on/off`，并删掉被取代的 `page.root_*` 键。

## 验证

```
cargo test -p skyward-ui        # 395 passed
cargo test -p skyward           # 7 + 2 + 1 passed
cargo clippy --workspace --all-targets -- -D warnings
ANDROID_NDK_HOME=/root/ndk/android-ndk-r29 \
  cargo clippy --workspace --all-targets --target aarch64-linux-android -- -D warnings
```

`cargo test --workspace` 里 `skyward-backup` 的 2 个用例在本机沙箱因临时目录权限（EACCES）失败，与 Root 改动无关。

## 产物

```
port/skyward-plq110-0.6.1-ossi.img  104857600 B
sha256 21113309553e7860c62325b0068d9ca7491ebe828f59c9cab5b1c7d7e5a3d9df
```

ramdisk 89,883,066 B，`system/bin/recovery` 21,295,872 B（含 8 个 KMI + ksud），另带 7-Zip（`system/bin/7zz`、`7z` 链接与许可）。
`skyward/device.toml` 与 `devices/PLQ110.toml` 逐字节相同。

## 上机要确认的

1. Root 页：KernelSU 未装、KMI 默认 `android15-6.6`、目标 `init_boot`（这台是 init_boot 机型）。
2. 把 `KernelSU.apk` 放到 `/sdcard/Skyward/`，写入 KernelSU；确认 `/data/media/0/Skyward/root/kernelsu.conf` 与备份镜像生成，重启后 KernelSU 管理器显示已安装。
3. 模块页：列表、开关、卸载标记；文件页 zip 的「安装为模块」。
4. Magisk 页（需 `Magisk.apk`）：写入/恢复。
5. 更新页：写完更新勾选「安装后自动补丁」，确认补丁在重启前完成且新槽位能起。
6. 恢复 stock：Root 页出现「恢复原厂 boot」并写回后，KernelSU 消失。

## 上机日志（2026-12-08）

首台测试机（PLQ110，ColorOS 17 / Android 17，内核 6.6.163）刷入后：

- 能进 Skyward，解密、WLAN、截图、控制中心均正常；`recovery.log` 依次记录
  mount、decrypt、WLAN 起来、截图保存。录屏与其设置已在后续版本整体移除。
- 该机内核**已内置 KernelSU v1.8.1（LingLuo 构建）**，recovery 启动时它就在
  `do_initcalls` 里跑；`/data/adb/ksud post-fs-data` 在 recovery 里因 /data 还没解密
  会报“找不到”，随后 Skyward 解密 /data 后正常。此类机器再往 boot/init_boot 写
  KernelSU 会在下次启动得到两个 KernelSU，因此 `install_inner` 现在会先查
  `/sys/module/kernelsu`、`/sys/kernel/ksu` 与 `/proc/kallsyms`，发现内核自带就
  拒绝并说明只差管理器 APK；Root 页同时把它显示为“已安装 / 内置”，不再画写入条。
  写入检查只针对**当前槽位**：OTA 写到另一个槽位时，新槽位的内核尚未运行，
  auto-root 仍可用 `ksud` 把 KernelSU 写进它的 init_boot。
- `recovery.log` 曾出现一次 `recovery failed: read /sys/class/udc/a600000.dwc3/state`
  后自重启（发生在 USB 控制器切到 host、UDC 目录消失时）。`usb_link` 现在把
  “控制器目录不在”当作未接电脑（`Unplugged`），不再让页面循环退出。

- 熄屏后再按电源键点亮，原先回到熄屏前的页面（截图里是控制中心），锁屏页不再出现。
  现在点亮时先回主页，再把 `Screen::Lock` 压上：锁屏的时钟/日期/电量照旧，向上滑
  直接回主页（控制中心不会留在下面）；若下面是尚未解密的 `Decrypt` 页，则仍回该页
  以便输密码。双击亮屏走同一个电源键路径，也一并生效。闹钟/充电完成等由工作主动
  点亮的情形不压锁屏，仍显示结果页。
- WLAN MAC 仍读不到 `/persist/wlan_mac.bin`，退回按序列号生成的
  `02:cf:7f:55:be:b1`（本地管理地址）。保存的 `CMCC-301-5G` 当时不在扫描结果里，
  列表中有其它 5G 网络，暂按“路由器不在范围/DFS 信道”处理，未改代码。

- WLAN 列表在密集环境里会超过原来三屏高的画布，底部几项画不出来也滚不到。现在
  页面先按三屏布局量出内容高度，超过时按实际高度重排一次；60 个网络的列表已验证
  能滚到最后一行和「添加网络」。
- 控制中心亮度条的触摸区原先从卡片左缘起，比实际滑轨宽一个内缩、且把卡片高度
  当成滑枕直径，拖动时滑枕和手指错位。触摸区改成和画出的滑轨逐像素重合后，
  按在滑枕上不动、拖到哪滑枕到哪。
- 控制中心顶部原先留一条只有返回箭头的空条，和参考图不一致。现在去掉空条和
  返回箭头，从状态栏下直接是时间、日期、网络名（关闭仍可上滑，或按返回键）。

- 控制中心里的「截图」原先只是拍图，面板不收回。现在先收起控制中心，重画下面那一页后再保存，
  照片是下面那一页；电源+音量下键的截图不受影响。
- 控制中心完全拉下后状态栏原先仍压在最上面。现在 `Screen::Control` 显示时不画状态栏
  （时钟、日期、网络名由控制中心自己从顶部写），部分下拉时仍保留，松手进入控制中心
  后隐藏。

- 控制中心的图标卡片原先左右各比下面的亮度条/设备状态卡多 6dp，三张卡的边对不齐。
  现在图标卡片与它们同用 `margin` 左右边；标记 1、2 的横线等长。
- WLAN：系统能连、recovery 扫不到的那个 `CMCC-301-5G` 是隐藏 SSID 或走 DFS 信道。
  两处改动一起上：
  1. `devices/PLQ110.toml` 增加 `[wlan] country = "CN"`，`wpa_supplicant.conf` 写入
     `country=CN`。系统是从 modem 拿到国家码才打开 5GHz DFS/149-165 信道的，recovery
     原先没有这一步，只剩世界域。
  2. 扫描里出现空 SSID（隐藏网络）且没有任何已保存网络在列表里时，按名字尝试最近使用
     的已保存网络（`scan_ssid=1`），不再要求它先出现在扫描结果中。
  这两项都还没上机确认；若仍扫不到，recovery 的 adb 里跑
  `wpa_cli -i wlan0 -p /tmp/skyward/wifi/sockets scan_results` 和 `iw reg get` 发我。

## 从 Skyward-Extra 搬来的锁屏与电源键

按 `echoskies-works/skyward-extra` 的录屏/AVB/锁屏/分区/电源键对比：录屏已按要求整体
移除；AVB、分区已对齐；真正缺的是锁屏和电源键：

- **电源菜单**：电源键短按仍是熄/亮屏；按住 600ms 打开菜单，电源+音量上也可打开。
  菜单四行：关机、重启、挂起、取消。关机/重启会再问一次；重启的第二问含「重启到
  系统 / Recovery / Bootloader」。音量上下移动、电源键确认、Back 退回或关闭，点卡片外
  关闭。挂起按 Extra 的现状只做确认，不真正挂起。
- **锁屏滑动**：锁屏不再是页面栈里的一张静态页，而是盖在唤醒前那一页上的整页 sheet。
  手指上拖 1:1 带着整张锁屏走，松手超过 18% 屏高或 1.2 屏/秒就继续滑走（520ms），
  露出下面那页；不足则 340ms 弹回。下面的页面在锁屏期间保持原样（渲染一次缓存），
  解锁后原样回来；启动时下面仍是解密页，唤醒后是主页。状态栏在锁屏时照常显示。
- 锁屏滑动已按 Extra 的参数：上拖超过 18% 屏高或速度超过 1.2 屏/秒即滑走，
  滑走 520ms、弹回 340ms。
- 电源菜单现在也按 Extra 的 sheet 形状画：标题居中、确认页带说明文字、每个键是独立
  的圆角按钮（确定/取消并排），不再是列表。底是把页面缩到 1/10、soften 三次再放大铺回，
  卡片 240ms 从底部升起；模糊底只做一次并缓存。
- WLAN 的隐藏网络回退已在实机日志确认：`joining CMCC-301-5G, the last saved network,
  though the scan did not show it`，随后 `192.168.1.8` 取得地址并 `reaches the internet`。

- 熄屏唤醒看不到锁屏的根因：`ui.rs` 每轮都调 `App::data_opened()`，而它一看到栈里有
  `Screen::Lock` 就把栈清成 Home。唤醒时锁屏压在已经打开的 Home 上，下一轮就被清掉。
  现在只有锁屏**直接压在尚未打开的 Decrypt 上**时才清栈，唤醒锁屏保留。
- 顺带修了控制中心「熄屏」tile：它原来走 `key(Power)` 的 chord，没有 key_up，
  600ms 后会打开电源菜单而不是熄屏；现在直接 `sleep`。

- 控制中心顶部：日期下面那行由所连 WLAN 名改成固定的 `Skyward`；WLAN 图标的文字
  也固定为「WLAN」，不再被长 SSID 挤出卡片。
- 控制中心改成浮层面板：只画到设备状态卡下沿，底部两角按卡片圆角裁切，下面是拉起
  控制中心时那一页（只渲染一次并缓存）。`pages::control` 原用 `fit`，会强制至少一屏高；
  现在按内容高度裁切，面板才真的停在状态卡下面。

- 控制中心面板可以跟着手指收回：在面板上向上拖，整块面板 1:1 上移、下面那页逐渐露出；
  松手超过面板高度 20% 或速度超过 1.2 屏/秒就继续滑走（260ms），否则弹回。
  点击图标的短按仍照常触发，不会误拖。

- 录屏功能已整体移除：设置里的开关、`Action::ToggleRecord`、`Effect::Record`、`State.recording`、
  后端 `Recorder` 与逐帧 PNG 写入、15 种语言的 `page.record_screen` 全部删除。

## 高级页：Root 管理器、分区管理、AVB、U 盘管理

- 高级页的「Root 模块」改为「Root 管理器」，打开 Root 页；KernelSU / Magisk / 模块
  三个入口都在 Root 管理器里，高级页不再单列模块。主页的 Root 图标也改名。
- 新增「分区管理」：刷入分区镜像、导出单分区镜像、文件系统管理、挂载管理四行，下面
  是分区列表（名称、文件系统、大小）。选「导出单分区镜像」后点分区，后台把
  `/dev/block/by-name/<name>` 复制成 `/sdcard/Skyward/partitions/<name>.img`，页面显示
  进度，可停止。
- 新增「AVB 校验」：逐块校验 / 启动校验两个开关（默认都关，即滑到底会关闭这两项），
  两个槽位当前 vbmeta 状态；备份位置可选内部存储或 U 盘；滑到底先备份当前槽位的
  vbmeta 到 `Skyward/avb/`，再把有 vbmeta 的槽位的两项校验按开关设置。bootloader 锁着
  时写 vbmeta 会失败并提示。
- 新增「U 盘管理」：显示是否连接/无法读取，打开文件管理（`/mnt/usb`），安全弹出
  （umount `/mnt/usb`）。

- 解密成功页也加了「已记住密码」开关：data 分区已打开 / 已重建后，标题和说明下面
  直接切换，和输密码页用的是同一个设置。

- 分区管理页现在列出 `/dev/block/by-name` 下的**全部**分区（不再只有 data/metadata/cache），
  大小用块设备的 BLKGETSIZE64 读，data/metadata 显示文件系统；导出可对任一分区进行。
- 控制中心的「设备状态」卡去掉了右侧箭头：它没有可打开的页面，不再画成可点。

- `my_manifest.img` 里的 build fingerprint 是 `OnePlus/PLQ110/OP6113L1:17/...`：设备是
  PLQ110，产品名是 OP6113L1。有人的全量包 pre-device 只写 OP6113L1，之前的别名只取
  `ro.product.model/name` 等，没取到产品名，于是被误判成别的机型。现在别名也读
  `ro.product.product.name`、`ro.product.system/vendor/odm.name`，并从
  `ro.build.fingerprint` 的第二、三段取产品名（PLQ110 的机器因此接受 OP6113L1 的包）；
  真正别的机型的包仍然拒绝。

- 用户给了 `recovery.fstab`：my_bigball / my_carrier / my_company / my_engineering / my_heytap /
  my_preload / my_product / my_region / my_stock 等是 super 里的 logical 分区，没有 by-name
  链接。分区管理页现在把 `/etc/recovery.fstab`、`/vendor/etc/fstab.qcom`、
  `/odm/etc/fstab.qcom` 里的分区也并进列表，by-name 的 `_a/_b` 归并到基名，所以列表能
  像 Extra 那样显示全部 logical 分区；physical 分区的大小仍从块设备读。

- 安装包的别名改为**配置驱动**：`devices/PLQ110.toml` 的 `[device] aliases = ["OP6113L1", "PLQ110"]`，
  recovery 启动时写 `/tmp/skyward-aliases` 并设同名 persist 属性，`phone()` 读到后并入别名。
  这样不依赖 ColorOS 的 my_manifest 是否挂载；OP6113L1 的包会被接受，别的机型仍拒绝。

- 分区导出失败的原因：列表里 logical 分区（my_bigball 等）和去掉 `_a/_b` 的物理分区
  在 `/dev/block/by-name/<名字>` 下没有链接，worker 直接 open 这个路径就失败。现在按
  by-name → mapper → `/sys/block/dm-*/dm/name` 找真实块设备，并自动带当前槽位后缀；
  进度从 0 开始、每 1 MiB 回报，分区导出页能看到进度。
- U 盘页打开和「重新扫描」时会把 `seen` 清空并连查两次，让刚插入、分区刚被内核枚举的
  U 盘在第二次查询里挂上；日志里仍没有 USB 设备时，是 OTG 主机角色/线材没起来，不是页面
  状态没刷新。

- 高级页移除「文件系统」这一行；文件系统管理只从「分区管理」里的入口进。
- 控制中心顶部时钟/日期/Skyward 之间的行距加大，时钟略小，三行不再挤在一起。

- 隐藏网络（扫描不显示、按保存的名字直接连）在「网络详情」里，若 supplicant 仍报
  NotFound，但网络是 joined 且不在扫描里（frequency=0 的合成项），状态显示「已连接」，
  不再显示「未找到该网络」。

- WLAN 页顶部的已连接卡也按隐藏网络处理：joined 阶段为 NotFound、但扫描里没有该网络时，
  副标题显示「已连接」，不只是网络详情页。
- U 盘拔掉/弹出后 `umount_detach("/mnt/usb")` 会返回 EINVAL，之前直接把 recovery 弄崩
  （日志 `recovery failed: detach /mnt/usb: Invalid argument`）。现在只记 kmsg、不失败；
  「安全弹出」成功后清掉 U 盘状态；文件管理在 `/mnt/usb` 且 U 盘不在时显示未连接提示，
  不再只显示「暂无文件」。

- 如果文件管理页已经停在 `/mnt/usb`，U 盘之后才被识别/挂载，`set_usb_drive` 现在会重新
  ReadDir，把刚挂上的根目录列出来，而不是一直停在「暂无文件」。

- WLAN 读 MAC 时 `mounted_by_name("persist")` 只比较 `/proc/self/mounts` 的来源是不是
  by-name 链接，persist 已挂在 `/mnt/vendor/persist` 时来源是 dm/sd 设备，于是又去挂一次，
  日志出现 `Device or resource busy`。现在两边都 canonicalize 后比较，直接读已挂载的 persist。

- 之前的「隐藏网络 joined 就显示已连接」会在 supplicant 仍报 NotFound、实际没连上时误报。
  现在去掉这层覆盖：WLAN 卡和网络详情都只按 `stage` 显示（正在连接 / 已连接 /
  未找到该网络 / 密码错误等），连接不上就如实显示。

- 主页 WLAN 行原来把所有非 Connected 的 joined 都写成「正在连接」，于是 WLAN 页显示
  「未找到该网络」时主页还在「正在连接」。现在主页也按具体 stage 显示
  （正在连接 / 未找到该网络 / 密码错误 / 连接失败等），两处一致。

- 刚打开 WLAN 时第一次扫描可能还没看到 5 GHz 的 AP（CMCC-301-5G 要连上别的网络才出现）。
  现在 WLAN 开着时每 10 秒自动再扫一次，5 GHz 网络自己就会出现，不需要先连别的网络。

- 上一版加了「每 10 秒扫描」，但 worker 的 `next()` 没把这个扫描到期时间算进去，
  没有别的定时器时 poll 一直阻塞，扫描实际不会发生。现在把 `scanned_at + SCAN` 加进
  `next()`，5GHz 列表会在 10 秒内自己刷新出来。

- 隐藏网络（如 CMCC-301-5G）原来只设 `scan_ssid=1`，定向扫描可能只覆盖 2.4G，
  要等连上 2.4G 才扫到 5G。现在给隐藏网络同时写 `scan_freq`（2.4G + 5G 常用信道），
  按保存的名字连它时会直接扫 5G 信道。

- 隐藏网络不会出现在普通扫描列表里，只有被点名才应答。WLAN 页新增「已保存的网络」一节：
  把系统保存、但当前扫描没看到的网络（如 CMCC-301-5G）列出来，点它就用保存的密码 +
  `scan_freq`（2.4/5G 信道）去连，不必先连 2.4G 的 CMCC-301。

- 已保存的隐藏网络若 supplicant 报 NotFound/Failed，工作线程每 30 秒重新用保存的密码
  点名连接一次（`JoinSaved`），直到连上或从扫描里看到它；状态仍如实显示。

- 对比 `skyward-plq110-shade.img`（0.5.1）的 `[wlan]`：它也加载 rfkill/cfg80211/qca、
  用同一个 supplicant、probe 用 gstatic.cn，但不设 `country`。我们把配置里的
  `country = "CN"` 去掉，和 shade 对齐；扫描/隐藏网络重试等代码保留。

- 按 `skyward-plq110-alias.img` 的 `[wlan]` 完全对齐：modules 只留 rfkill/qca_cld3_kiwi_v2
  （cfg80211 交给 modules.dep），只写一条 WCNSS_qcom_cfg.ini，不设 MAC（去掉
  mac/mac_from_serial），probe 改回 gstatic.com，保留 warm_at_startup 且不设 country。
  代码里的周期扫描、已保存网络和 30 秒重试不变。
- 同时把 alias 配置里的 `ota_devices = ["OP6113L1"]` 写进 device.toml（当前解析器忽略，
  不影响手刷）。

- 锁屏按需求保持跟手 sheet，并恢复状态栏：锁屏顶部照常画状态栏（时间/信号/电量），
  中间的大时钟/日期/电量仍在；从状态栏位置按下也由锁屏拖动接管，不会误拉控制中心。

- 合并上游 `kirklin/skyward` 0.6.0（ff `5ff1679`），版本改为 `0.6.0-ossi`；保留本移植的
  设备配置、根管理/分区/AVB/USB/电源菜单/跟手锁屏页面，并适配上游的新类型：
  `DeviceInfo` 的 storage/cpu/kernel 改为 Option、`Item.unread`、`Manifest.name/note`、
  `download::fetch` 的新长度参数。图像改名为 `port/skyward-plq110-0.6.0-ossi.img`。

- UI 已整体换成上游 0.6.0 的页面/运行时（含编辑器、备份命名、Logs、文件多选、新设置等）。
  注意：上游 UI 没有本移植后来加的锁屏、电源菜单、AVB、分区管理、USB 和根管理页面，
  这一版不包含它们；需要时按上游接口重新移植。

- 上游 UI 启动日志里 battery 读 0%：init 的 `on init` 在 /vendor 挂载前执行
  `gauge_authenticate`，电量计没有认证。配置里补一条 oneshot 服务，在挂载后运行它。

- 上游 UI 下触控失效：启动 OPLUS 的 HBP5 触控服务（/odm/bin/hw/...hbp5-service），
  并把 /dev/hbp0、/dev/hbp_core 交给 system；输入层才有触摸设备。
- 亮度失效：OPPO 面板不在 Xiaomi 的 normal-max 属性里，上游查找失败后整个背光不打开；
  找不到时回退到 `max_brightness`，亮度条恢复。

- 亮度改用直线刻度（上游 0.6 的 HLG 曲线在 50% 只有约 10% 光，太低）：滑块一半
  就是面板 normal max 的一半，和本移植旧版一致。

- 电量 0%：本机 `/vendor/bin/gauge_authenticate` 根本不存在，电量计无法认证。`battery_now`
  不再相信 0%：依次尝试 OPLUS 的 `ui_soc`/`batt_soc`，再按 `vbat_mv`/PMIC `vbat_sns`
  电压估算（±10%），避免一直显示 0。

- 电量计认证不了时，充电状态从 `/sys/class/power_supply/*/online` 判断；没有这类
  电源时读 OPLUS 的 `wired_online`。插着电显示 Charging（电量 100 则 Full），没插显示
  Discharging，不再一直是 Unknown。

- 移植页面已放回（锁屏/电源菜单/AVB/分区/USB/根管理），UI 回到本移植版本，后端仍是 0.6.0。
- 充电：vendor 没有 gauge_authenticate，gauge init 超时。新增开机服务尝试其他路径的
  gauge_authenticate，并在存在时写 charging_enabled/charger_enable=1；日志带 `skyward-chg:`。

- 控制中心：分区管理磁贴指向 `Screen::Partitions`（之前误指 Filesystems）；重启磁贴改为
  弹出电源菜单；从控制中心打开的页面返回时，控制中心面板一并收回。
- WLAN 开关状态写入设置；下次启动若上次为开，自动 `Wlan(On)`，不再默认关闭。

## 从 17 系列 v0.5.22/v0.5.50 移植

- **第二空间 999**：解密与清应用数据共用一条判据——999 有独立锁、且没有代填凭据时，
  恢复有意把它留着（跳过它的 CE 目录），不再让「用户 999 尚未解密」拦住整趟清除；
  有代填凭据但带解失败时仍按未解密处理，挡住清除（`skyward-crypto/src/data.rs`、
  `skyward/src/wipe.rs`）。
- **手动 IP**：WLAN 页新增入口，地址/掩码/网关/DNS 四格，两格一行；点「使用这组地址」
  即不再走 DHCP，写不进内核（网关不在同网段等）会退回 DHCP 并说明原因。地址存进设置，
  开机自动开 WLAN 时一并交给线程（`skyward-ui` 的 WLAN 页、`skyward/src/wlan.rs`）。
- **/vendor 卸载**：装东西前 `services::pin()` 只认识配置里的程序，Skyward 自己 spawn 的
  `wpa_supplicant`（和系统 logd）不在名单，`/vendor` 上有进程映射就卸不掉。现在把这两类
  补进名单再 pin（`skyward/src/main.rs` 的 `ourselves()`、`skyward-config` 的 `Service::at`）。
- **磁贴颜色**：控制中心选择页点左侧图标循环换色（8 色），颜色存进设置，控制中心磁贴
  亮起时用这色；没选过仍是强调色（`pages.rs` 的 `TILE_COLORS`、`Action::TileColor`）。
- **强调色**：设置 → 外观 → 强调色，9 种预设加「默认」；选中的颜色存进设置，页面主题的
  accent 立刻用它（`app/state.rs` 的 `accent`、`App::theme()`、`pages.rs` 的 `accent`）。

- **壁纸文件夹**：设置「外观 → 壁纸」填一个文件夹（jpg/png），页面列出其中的图片供选；
  锁屏背景用选中的那张，没选或读不到时回到安装系统的壁纸。
- **首页布局备份**：设置「外观 → 首页布局」把当前磁贴的显隐、顺序和颜色写到内部存储
  `Skyward/layout.txt`，也可以从该文件读回；文件不存在或不含可用磁贴时保持原样。

17 系列 v0.5.23 的 eSE/`serve_elements` 没有搬：Ace 6 没有 weaver，密钥只走 TEE。

镜像：`port/skyward-plq110-0.6.0-ossi-20261212.img`，104,857,600 B，
sha256 `f7359e7025e1feca6c46b05819d9acda5770c1ae30bf1837882c0a49f9ac114d`，
ramdisk 86,681,039 B，`system/bin/recovery` 20,859,688 B（sha256 `e4183559…`）。
UI 测试 417 通过，clippy 无警告。

壁纸/布局版镜像：`port/skyward-plq110-0.6.0-ossi-20261212-look.img`，104,857,600 B，
sha256 `d964d7874dc80ad509845b2d184c1727b2e75df478fe1cb1cc7ad6278a10cced`，
ramdisk 86,695,966 B，`system/bin/recovery` 20,867,224 B（sha256 `62056ca2…`）。
UI 测试 419 通过，clippy 无警告。

## 移植 pudding 首页（分组/排序/标题）

- **分组**：首页不再是一张固定列表，而是按分组摆条目——默认「刷机与备份」「工具」「系统」「设置」，
  每组一张卡，组名是 `@install`/`@tools`/`@system`/`@settings` 这类键，切语言后组名跟着变。
- **排序**：默认「设置」组里有「首页排序」一条；排序页里点一条拿起、再点另一条放到它前面
  （可跨组，落到那条所在的分组），再点已拿起的那条放下；底部「恢复默认分组」回到初始布局。
- **标题**：排序页顶部一行打开标题页，输入后首页大标题与折叠栏都用它；留空显示 `Skyward`。
- 实现：`skyward-ui/src/app/home.rs`（Entry/Section/default_sections/normalize/section_name）、
  `settings.rs` 的 `home_sections`/`home_title`、`Frame.title` 改为 `Cow` 以承载设置的标题、
  首页与排序页在 `pages.rs`，动作在 `act.rs` 的 `HomePick`/`HomePlace`/`HomeReset`。
- 还没搬的 pudding 首页件：账号卡上的头像与设备名、首页「四框」统计的充电功率（要接 pudding 的
  charge 后端）；壁纸缩略图/滑杆与强调色在下一阶段。

首页版镜像：`port/skyward-plq110-0.6.0-ossi-20261212-home.img`，104,857,600 B，
sha256 `8fc0955d4988860c66ced2751bdf46fdaf8ec449c8c4dcd97d14d2f9588bdb54`，
ramdisk 86,708,136 B，`system/bin/recovery` 20,875,272 B（sha256 `3f22e920…`）。
UI 测试 421 通过，clippy 无警告。

首页+强调色版镜像：`port/skyward-plq110-0.6.0-ossi-20261212-home-accent.img`，104,857,600 B，
sha256 `f9994b2ba1c5b01a27942a018c7672360dd86e2c42fd7083aba730829e9bfc4f`，
ramdisk 86,713,412 B，`system/bin/recovery` 20,876,400 B（sha256 `c6a9e58c…`）。
UI 测试 422 通过，clippy 无警告。

## 移植 pudding 壁纸浏览、四框与布局备份补全

- **壁纸浏览页**：文件夹里的图以两列缩略图列出（最多 6 张），选中那张加描边；下面四根滑杆调
  压暗、缩放、左右、上下，锁屏背景按这些值重采样。缩略图与原图都在 `wallpaper.rs` 里解码，
  缩略图有缓存；`Canvas::paint_picture_in()` 负责把图铺进页面（分条绘制时也成立）。
- **四框**：首页设备卡下新增一张四格卡——当前槽位、数据分区、可用空间、电量，对应 pudding
  首页账号卡下的四格读数。
- **布局备份补全**：`Skyward/layout.txt` 现在也写首页分组（`section=`/`entry=`），导入时一并恢复；
  旧的只有 `tile=`/`color=` 的文件仍能读。

pudding UI 版镜像：`port/skyward-plq110-0.6.0-ossi-20261212-puddingui.img`，104,857,600 B，
sha256 `65266be1737e5b83055575d18011737246036fd0526d8a9f379cda6e2cff1dde`，
ramdisk 86,723,544 B，`system/bin/recovery` 20,878,224 B（sha256 `8698a8ec…`）。
UI 测试 423 通过，clippy 无警告。

## 文件服务（无线传输）

- **后端**：`crates/skyward/src/fileserve.rs` 从 17 系列 0.5.22 原样搬来（纯 std：目录页、下载、上传，端口 8080，每个请求一个线程，关闭时 join）；
  `ui.rs` 持有 `Option<fileserve::Server>`，`Effect::ServeFiles` 起停。
- **页面**：`Screen::Serve`，首页「工具」组里的「无线传输」。文件夹可填（默认 `/data/media/0`），
  开关启动/停止；地址取 WLAN 已连接时的 IPv4，拼成 `http://<ip>:8080`，没连 WLAN 时显示 `<phone>`。
- 与 pudding 的差别：没有二维码/门户页（另一台设备扫码输入网址那条），也没有文件选择器选文件夹；
  目录列表、下载、上传本身相同。

文件服务版镜像：`port/skyward-plq110-0.6.0-ossi-20261212-serve.img`，104,857,600 B，
sha256 `76b4efc2f6eb0b160ff2c4b2db36a94371321be7db56a25051ffa34b37a72be0`，
ramdisk 86,735,264 B，`system/bin/recovery` 20,880,896 B（sha256 `7cf36621…`）。
UI 测试 424 通过，clippy 无警告。

## 链接下载（网络下载）

- **后端**：`crates/skyward/src/fetch.rs` 从 17 系列 0.5.22 搬来（ureq：HEAD 问长度、GET 流式写入，
  可停，停下删掉半截文件）；`ui.rs` 每轮 poll 进度与结束。
- **页面**：`Screen::Fetch`：网址输入、开始/停止、进度卡；文件存到 `/data/media/0/Download`，
  名字取网址最后一段。
- 首页「工具」组里有「网络下载」。
- 与 pudding 的差别：没有二维码门户（另一台设备扫码输入网址代填），也没有
  `/sdcard/Download/link.txt` 那条读取入口。

链接下载版镜像：`port/skyward-plq110-0.6.0-ossi-20261212-fetch.img`，104,857,600 B，
sha256 `02fa569dacb0b5045c08ae9b59df06c2a97eedc7cb4a8710862cf14236c735a2`，
ramdisk 86,744,145 B，`system/bin/recovery` 20,881,776 B（sha256 `7a8b661a…`）。
UI 测试 425 通过，clippy 无警告。

## 应用管理 / 系统应用

- **后端**：新 `crates/skyward/src/apps.rs` 读 `/data/app`（包名取文件夹名 `-` 前那段，大小递归求和，
  安装/更新时间从 `/data/system/packages.xml` 的 `first-install-time`/`last-update-time` 取）与六个系统应用目录；
  `appstate.rs` 从 0.5.22 原样搬来（停用/启用排队给系统启动后的 `pm` 脚本执行）。
- **页面**：`Screen::DataApps`（应用管理）与 `Screen::SystemApps`（系统应用）两张列表，
  点一行进 `Screen::AppInfo`：导出 APK（复制到 `/data/media/0/Skyward/apks/<包名>.apk`）、
  停用/启用（排队）、删除（只限 `/data/app/`，要点两次确认）；两页底部互相切换。
- 首页「工具」组里有「应用管理」「系统应用」。
- 与 pudding 的差别：**没有解析 APK 里的应用名、版本和图标**（行首只显示包名，图标是统一的 Layers），
  系统应用按目录名取包名；pudding 的 AXML/ARSC 解析、图标解码那一套没有搬。

应用管理版镜像：`port/skyward-plq110-0.6.0-ossi-20261212-apps.img`，104,857,600 B，
sha256 `b6eaeaa716feb3edfbc5eb196963ca60dd5cad693c785ec5372ff93e109c0bf2`，
ramdisk 86,760,856 B，`system/bin/recovery` 20,888,576 B（sha256 `af4840bf…`）。
UI 测试 426 通过，clippy 无警告。

## 镜像备份

- **后端**：`partition.rs` 增加 `images()`（列 `/data/media/0/Skyward/partitions/*.img`）与 `Restorer`
  （把镜像分块写回同名分区，可停，进度经事件回报）。
- **页面**：`Screen::ImageBackup`（分区页里的「镜像备份」、首页「工具」组）：上半把分区导出成镜像
  （复用原有 `ExportPartition`），下半列出已有镜像，选中后可「写回同名分区」或「删除」；
  `Screen::ImageRestore` 显示写回进度，可停。
- 与 pudding 的差别：只能读写 `/sdcard/Skyward/partitions`（没有存放位置选择、没有镜像时间/校验显示），
  写回按文件名找分区、**没有二次确认**；pudding 的镜像列表信息更全。

镜像备份版镜像：`port/skyward-plq110-0.6.0-ossi-20261212-images.img`，104,857,600 B，
sha256 `913b692f34be8aa20dfc0b8c5120e8b7cca1b51c246bff329880c7e0e867eb31`，
ramdisk 86,771,456 B，`system/bin/recovery` 20,890,096 B（sha256 `6113e0a6…`）。
UI 测试 427 通过，clippy 无警告。

## U 盘 OTG 文件页

- **页面**：`Screen::FilesOtg`，从 U 盘页的「打开文件」进入，标题是「U 盘」；复用文件管理器的
  `listing`（它本来就以 `/mnt/usb` 为根，处理没插盘/读不了的状态）。进入前记住文件管理器自己的文件夹，
  返回时恢复，不再把内部存储的浏览位置留在 U 盘上。
- 与 pudding 的差别：没有单独的 OTG 状态（借用文件管理器的文件夹与复制/移动/删除），也没有 OTG 页底部的
  「内部存储」跳转；回到 U 盘页即恢复。

OTG 版镜像：`port/skyward-plq110-0.6.0-ossi-20261212-otg.img`，104,857,600 B，
sha256 `05d38d005db7a025130bff62bf0dee71fa22acf27bf2a1fb870fab69e7f21a8a`，
ramdisk 86,772,134 B，`system/bin/recovery` 20,890,096 B（sha256 `76f120b8…`）。
UI 测试 428 通过，clippy 无警告。

## 录屏

- **模块**：`record.rs`（MJPEG 的 AVI/MP4，编码线程 + 写线程、边录边写）与 `mp4.rs` 从 0.5.22 原样搬进
  `skyward-ui`，`Cargo.toml` 只加 `image` 的 jpeg 特性。
- **页面**：`Screen::Record`：状态/已录/文件/规格、四档设置（分辨率/画质/帧率/容器，录制中锁住）、开始/停止；
  文件写到内部存储的 `DCIM/Screenrecords`。
- **接线**：`ui.rs` 每帧 compose 后 `push` 给录像器，停止时 `finish` 收尾；`App::tick` 按秒更新已录时长。
- 与 pudding 的差别：没有滑动确认，直接按钮开始/停止；悬浮胶囊已补（见下）。

录屏版镜像：`port/skyward-plq110-0.6.0-ossi-20261212-record.img`，104,857,600 B，
sha256 `b287653d7d528a2a980bfe78149ba73eb4b4934310bece03d05a163de9e8716b`，
ramdisk 86,838,323 B，`system/bin/recovery` 20,891,600 B（sha256 `5ebc9b98…`）。
UI 测试 433 通过，clippy 无警告。

## 控制中心（圆角磁贴 / 面板内编辑 / 添加）

- **外观**：磁贴从圆形改成 pudding 的圆角方块（边 52dp、圆角 15dp），四枚一行，图标居中、名字在下。
- **编辑**：亮度条右侧的「编辑」进入面板内编辑——每枚磁贴右上角出现叉（点一下拿掉），点一枚拿起、再点另一枚
  放到它前面；磁贴卡片下面出现「添加磁贴」（还没摆上的，点一下加到最后）与「完成」；「编辑」变成「完成」，点它退出。
- **实现**：`control_edit`/`control_pick` 状态，`ControlEdit/ControlDone/ControlPick/ControlPlace/ControlRemove/ControlAdd`
  动作，顺序逻辑在 `app/control.rs`（基于 `pages::shown_tiles`）。
- 与 pudding 的差别：**没有拖动换位**（点选后放置），没有面板顶部的铅笔（入口仍是亮度条右边的「编辑」），
  没有长按；磁贴的开关状态仍只对 WLAN/文件传输显示。

控制中心版镜像：`port/skyward-plq110-0.6.0-ossi-20261212-control.img`，104,857,600 B，
sha256 `d4dda39e2706414fb69556671347cf0d987356deb26e12fbb1964ddd82555f79`，
ramdisk 86,844,626 B，`system/bin/recovery` 20,891,600 B（sha256 `d71239e2…`）。
UI 测试 434 通过，clippy 无警告。

从 link.txt 读链接版镜像：`port/skyward-plq110-0.6.0-ossi-20261212-linkfile.img`，104,857,600 B，
sha256 `78aa38b5ab2c8961a247d24fdbe55261f9d97949d5eadc0ec20ff92a479a1934`，
ramdisk 86,845,341 B，`system/bin/recovery` 20,891,600 B（sha256 `c869122a…`）。
UI 测试 435 通过，clippy 无警告。

## emoji 彩色字体与渲染（参照 glass 0.5.32 补）

- **模块**：`emoji.rs`（699 行）从 17 系列 0.5.22 源码搬到 `skyward-ui`；COLR/CPAL 的矢量 emoji 按层取轮廓上色，
  国旗用 CBDT 位图的 `NotoColorEmojiFlags.ttf`；两份字体在 `/skyward/` 找不到时再找已安装系统的
  `/mnt/system`、`/system`、`/vendor`。
- **接线**：`Face`/`Fonts` 共享一个 `emoji::Slot`；`Canvas::text_width` 与 `text_with` 遇到两个区域指示符先拼旗，
  再按单个 emoji 取图贴上去，变体选择符/零宽连接符/键帽合成符不占位；界面字体没有的形状不再画成方框。
- **字体与许可**：`resources/fonts/NotoColorEmoji.ttf`、`NotoColorEmojiFlags.ttf`、`NotoColorEmoji-OFL.txt`，
  打包脚本校验三份的 SHA-256 并用 `--also` 放进 `skyward/`；字体许可页新增 Emoji 一节。
- 测试：emoji 模块 3 个（含逐字形画图）与 `font` 的 grinning face 测试；UI 测试 439 通过。

emoji 版镜像：`port/skyward-plq110-0.6.0-ossi-20261212-emoji.img`，104,857,600 B，
sha256 `465c086cdf89d02fabef38618c35d91b5a26309407976a6300477057bf1314a0`，
ramdisk 89,832,606 B，`system/bin/recovery` 20,917,168 B（sha256 `3c39f789…`）。

## 应用管理与模块页的搜索（参照 glass 0.5.32 补）

- **应用管理/系统应用**：页面顶部加搜索框（`Field::AppsSearch`），按应用名或包名过滤；列表的命中仍按原始下标
  （`OpenDataApp/OpenSystemApp`），过滤后切到空列表给「没有匹配的应用」。
- **模块**：页面顶部加搜索框（`Field::ModulesSearch`），按模块名、about、note 过滤；开关命中按原始
  `ModuleOpen` 下标；没有匹配给「没有匹配的模块」。
- 两处都带屏上键盘（回车位是「完成」），`apps_search`/`modules_search` 存在 state 里，切页不丢。

搜索版镜像：`port/skyward-plq110-0.6.0-ossi-20261212-search.img`，104,857,600 B，
sha256 `90cd19763e9dd73a1b81b4106a26319c90d8a4fff140b1d10fa6ec2c05bcbc3a`，
ramdisk 89,834,432 B，`system/bin/recovery` 20,917,168 B（sha256 `652c1d23…`）。
UI 测试 440 通过，clippy 无警告。

## 控制中心长按进编辑（参照 glass 0.5.32 补）

- 磁贴区上方有一句提示：平时「长按磁贴可以摆磁贴」，编辑时「点一枚拿起，再点一枚放到它前面」。
- 手指按住任一磁贴 550 ms，面板进入编辑（带一下振动），进入后松手不会再当成点了这枚磁贴；
  亮度条右边的「编辑」仍是另一个入口。
- 实现：`App` 的 `tile_hold`/`tile_held`；`Touch::Down` 在控制中心记下按住（滑块/编辑/完成/返回除外），
  `Move` 超过阈值或 `Up` 清掉，`App::tick` 到点触发 `Action::ControlEdit`。

长按编辑版镜像：`port/skyward-plq110-0.6.0-ossi-20261212-hold.img`，104,857,600 B，
sha256 `3dbb696f52187b76598bb9b656c42941ce784191dc33d3648b617e4abb5808d1`，
ramdisk 89,835,148 B，`system/bin/recovery` 20,917,168 B（sha256 `2430f380…`）。
UI 测试 441 通过，clippy 无警告。

## 文件服务选文件夹与 U 盘快捷复制/移动（参照 glass 0.5.32 补）

- **文件服务选文件夹**：Serve 页新增「从文件管理器选择」，打开文件管理（从当前 `serve_dir` 开始），
  右下角圆钮变成「用这个文件夹」（勾）；选中后回到传输页，`serve_dir` 取当前文件夹；若服务在跑，
  随之用新文件夹重启。
- **U 盘快捷动作**：文件详情页在内部存储、且插着 U 盘时给「复制到 U 盘」「移动到 U 盘」；在 `/mnt/usb`
  上时给「复制到手机」「移动到手机」。一键把该条目放上剪贴板并跳到目标文件夹（U 盘页/内部存储），
  底部的粘贴条确认落位。
- 实现：`Action::ServePick/ServeUseHere/ToDrive/ToPhone`，`state.serve_picking`，文件页圆钮按 picking 切换。

servepick 版镜像：`port/skyward-plq110-0.6.0-ossi-20261212-servepick.img`，104,857,600 B，
sha256 `259582f472c563058c3f5cf49b8efbdccf380dddf82537fd058df7c55b52418b`，
ramdisk 89,836,947 B，`system/bin/recovery` 20,917,168 B（sha256 `cace6463…`）。
UI 测试 443 通过，clippy 无警告。

## 高级页精简

- 按截图标记，从「高级」页移除：分区管理、AVB 校验、U 盘管理、导出日志、Root 管理器。
- 保留：文件管理、终端、修复 SELinux 上下文、系统更新。
- 这五页仍可从首页进入（工具组：分区管理/U 盘/导出日志；系统组：AVB/Root），只是不再列在高级页。

高级页精简镜像：`port/skyward-plq110-0.6.0-ossi-20261212-advanced.img`，104,857,600 B，
sha256 `604c47cecd81a3964133f5409491f4ddb3debc0c488cb617fb0a248501428022`，
ramdisk 89,836,846 B，`system/bin/recovery` 20,917,168 B（sha256 `02a12d2b…`）。
UI 测试 443 通过，clippy 无警告。

## 高级页再去掉系统更新

- 「高级」页移除「系统更新」一行，现在只剩：文件管理、终端、修复 SELinux 上下文。
- 系统更新页仍可从首页的更新卡进入；`update_value`（只给高级页那行用）随之删除。
- 打开更新页的效果没变：`Action::Open(Screen::Update)` 仍返回 `ReadUpdate`（联网时再加 `CheckUpdate`）。

advanced2 镜像：`port/skyward-plq110-0.6.0-ossi-20261212-advanced2.img`，104,857,600 B，
sha256 `e2463d7e0288d5201c464fd9f0d283d4753ee81703b2570368c42870eb8b2d01`，
ramdisk 89,834,368 B，`system/bin/recovery` 20,917,168 B（sha256 `704b3903…`）。
UI 测试 443 通过，clippy 无警告。

## 录屏悬浮胶囊

- 录制中在任何页面上都画一枚黑色胶囊：左边红点暂停/继续（暂停时变白底两道杠），中间是已录时长，
  右边白方块停止这一段；手指按住胶囊任意位置可拖到屏幕任意处（位置在本次启动内保留）。
- 胶囊由 `compose` 在页面/充电画面之后、压暗之前画；命中在图层面单独记（`record_hits`），
  `Touch::Down` 先于页面命中拦下，`Move` 拖动，`Up` 在没拖动时判断点是红点还是方块。
- `Effect::RecordPause(bool)` 交给录像器 `set_paused`，暂停时写线程从停下的地方接着记时间轴；
  录屏页的状态也会显示「已暂停」。

胶囊版镜像：`port/skyward-plq110-0.6.0-ossi-20261212-pill.img`，104,857,600 B，
sha256 `82a80353f8713563695b5acf918ffe85941d30d7781ef6814597639ea483e2f5`，
ramdisk 89,839,909 B，`system/bin/recovery` 20,917,168 B（sha256 `983d53b5…`）。
UI 测试 444 通过，clippy 无警告。

## 壁纸页键盘按需出现

- 壁纸页不再常驻屏上键盘：进入页面时没有键盘，「调整」的压暗/缩放/左右/上下和底部说明都完整可见；
  点文件夹输入框才出键盘（同时显示光标），按「应用」（回车）读一次文件夹并收起键盘。
- 实现：`state.wallpaper_typing`；`Action::TypeInto` 在壁纸页置真，回车置假并 `Effect::ReadWallpaper`；
  页面按它决定画不画 `keyboard_hits` 与 `caret`；进页面（`arrive_at`）时复位。
- 顺带修掉 `Action::TypeInto` 对非「添加网络」页的 `expect` 崩溃：现在只在 WlanAdd 页改字段焦点。

壁纸键盘版镜像：`port/skyward-plq110-0.6.0-ossi-20261212-wallkb.img`，104,857,600 B，
sha256 `5b469d2fc7ffc0d9e239d44847d8da8cf4e625bca8156d967abfd8596d44153a`，
ramdisk 89,840,532 B，`system/bin/recovery` 20,917,168 B（sha256 `4c965252…`）。
UI 测试 445 通过，clippy 无警告。

## 所有输入框页统一为按需键盘

- 壁纸、无线传输、网络下载、应用管理/系统应用、模块、首页标题这几页：进入时都没有屏上键盘，
  点各自的输入框才出键盘（并显示光标），按「应用/下载/完成」（回车）执行该页的默认动作后收起。
- 实现：`state.typing`（原 `wallpaper_typing` 泛化）；`Action::TypeInto` 对这些页置真；
  `Cap::Enter` 对这些页先置假再执行（服务页起停、下载页开始、标题页 trim 后返回、列表页只收起）；
  `arrive_at` 对这些页复位；页面按 `s.typing` 决定画不画 `keyboard_hits` 与 `caret`。
- 仍然常驻键盘的页：搜索页（整页就是搜索）、WLAN 密码/添加/静态地址、重命名、终端、编辑器——这些页的键盘就是页面本身。

统一键盘版镜像：`port/skyward-plq110-0.6.0-ossi-20261212-keypads.img`，104,857,600 B，
sha256 `3ff57e2859c54094471f55c29dfad33929ec22383b75a549ce0bd6b95115bf6e`，
ramdisk 89,841,493 B，`system/bin/recovery` 20,917,168 B（sha256 `1d6334a3…`）。
UI 测试 446 通过，clippy 无警告。

## 双击亮屏修复

参照 shade 镜像（0.5.1）的输入层：它把触控 IC 自己报的 `KEY_WAKEUP` 当成唤醒事件；up-full 的输入层原来只认
电源/音量/返回四个键，`KEY_WAKEUP` 被直接丢掉，触控 IC 的原生双击（屏幕完全熄灭、坐标停止上报时只剩这个键）
因此完全无效。

- `crates/skyward/src/input.rs`：`Event` 新增 `Wake`；`KEYS` 加入 `KEY_WAKEUP`；读到 `KEY_WAKEUP` 按下时发 `Event::Wake`。
- `crates/skyward/src/ui.rs`：`Incoming::Input(Event::Wake)` → `app.gesture_wake(now)`。
- `App::gesture_wake`：设置里「双击亮屏」开着且屏幕是黑的，就 `wake` 并叠上锁屏；已亮时什么都不做。
- 后端软件双击的判定从 `panel(now).is_some()` 改成 `display_on()`：熄屏渐暗的那段和充电画面都算「黑」，
  以前这期间的触摸被页面丢掉、双击也接不上；现在第一下记账、第二下亮屏。
- 测试：`the_controllers_own_double_tap_lights_a_dark_panel_and_never_a_lit_one`（亮屏、不误触、开关关闭时无效）。

双击版镜像：`port/skyward-plq110-0.6.0-ossi-20261213-dtap.img`，104,857,600 B，
sha256 `187933e8fdcdf0faeb03da4e63ef12c43ddf8cb0629a19bd1309d2c16d74f793`，
ramdisk 89,841,849 B，`system/bin/recovery` 20,917,168 B（sha256 `1b0f2902…`）。
UI 测试 447 通过，clippy 无警告。

## 键盘：返回先收键盘，进页不再常驻

- 输入框页（壁纸、无线传输、下载、应用管理/系统应用、模块、首页标题）键盘弹出后，按返回**第一下先收键盘**、
  页面不动；第二下才离开页面。以前返回直接退页，键盘跟着页面一起消失。
- 所有页面 `open()` 时都把 `state.typing` 复位：之前从「设置 → 壁纸」这类不走 `arrive_at` 的入口再次进入，
  键盘会保留上次的展开状态、变成常驻；现在不管从哪个入口进，都先没有键盘。
- 测试：`back_puts_the_keyboard_away_before_leaving_the_page`（第一下收键盘、第二下退页、重进无键盘）。

返回键版镜像：`port/skyward-plq110-0.6.0-ossi-20261213-backkey.img`，104,857,600 B，
sha256 `f368fd28fc7a4d857e7f9e2b714010249e396ac0a2e9d086c597d4abfb3f7f52`，
ramdisk 89,841,815 B，`system/bin/recovery` 20,917,168 B（sha256 `df989171…`）。
UI 测试 448 通过，clippy 无警告。

## 移除截图标记的入口

- **高级**：去掉「文件管理」，只剩「终端」「修复 SELinux 上下文」。
- **Root**：去掉「模块管理」一行（KernelSU/Magisk 与刷机后自动修补保留）；模块页仍可从首页「工具」进入。
- **设置**：去掉「磁贴」一行；去掉整个「关于」组（关于本机、Skyward 更新）。磁贴选择页仍可从控制中心编辑进入；
  关于页仍可从首页设备卡进入；Skyward 更新页仍在首页「设置」组。
- **首页**：`Entry::Terminal`、`Entry::Relabel` 两个条目从枚举与默认分组里移除，首页「工具」组不再有「修复 SELinux 上下文」
  和「终端」；旧布局文件里的 `terminal`/`relabel` 会因为不再认识这两个名字而被丢掉。
- 这两个页面本身没删：终端在设置→调试、修复 SELinux 上下文在高级页都还在。
- 生成文案表加了 `#[allow(dead_code)]`：删掉入口后个别翻译键暂时没人用，不再让 clippy 报死代码。

清单版镜像：`port/skyward-plq110-0.6.0-ossi-20261213-clean.img`，104,857,600 B，
sha256 `e6b7da7e58b19a7334856b26f9e28ca2ac8f87bc8bb2744efd90c92ebad63aee`，
ramdisk 89,838,953 B，`system/bin/recovery` 20,917,168 B（sha256 `0d4afa11…`）。
UI 测试 448 通过，clippy 无警告。

## 控制中心改成 shade 视频里的样式

按 `11177.avi`（glass 0.5.32 的录屏）重画控制中心，替换掉之前的圆角方块磁贴：

- **整块深色面板**：控制中心自己用暗色主题（`Theme::dark`），与灯亮/灯暗无关；下垫的页面按原主题画完再压暗 55%，
  底部露出被压暗的页面。
- **顶部**：大时钟、日期、`Skyward`；右上角圆形按钮——平时是铅笔（进编辑），编辑时是蓝底白勾（完成）。
- **磁贴**：圆形，四枚一行，图标白色、名字在下方；亮着的用强调色/自定义色，灭的是深灰；编辑时每枚右上角一个深色 ×，
  点一枚拿起、再点一枚放到它前面。
- **添加磁贴**：编辑时在网格下方按六枚一行摆出还没启用的磁贴（圆形图标+名字）：终端、备份、恢复、文件系统、双系统、镜像备份。
  磁贴目录从 12 枚扩到 18 枚，默认仍只摆前 12 枚，其余在「添加磁贴」里。
- **两个胶囊**：亮度（自绘太阳）和振动强度（自绘三根竖条）并排，左侧圆形图标、填充到滑杆位置，点/拖即调。
- **设备状态卡**：深色卡片，蓝底手机图标 +「设备状态」+「已解密 · 槽位 B · 95% · 35.0°C」这样的读数。

shade 版镜像：`port/skyward-plq110-0.6.0-ossi-20261213-shade.img`，104,857,600 B，
sha256 `de0684caac42340782b5fc8d90a5fe315e6fb4788964ae70dcc349c55ae36a80`，
ramdisk 89,839,686 B，`system/bin/recovery` 20,917,168 B（sha256 `149af6e6…`）。
UI 测试 448 通过，clippy 无警告。

## 双击亮屏第二次修：别把触控控制器一起睡掉

上一版只补了 `KEY_WAKEUP`，真机上双击还是没反应。原因在显示侧：熄屏时代码在背光归零后调用
`Surface::rest()`（5 秒后 `turn_off()`），而这块屏的触控控制器**跟着面板的 rest 一起睡**——控制器一睡，
坐标和 `KEY_WAKEUP` 都不再有，软件双击自然收不到。

改法：熄屏只把背光降到 0，面板保持 running、帧缓存全黑，不再 `rest()` / `turn_off()`。控制器因此一直醒着，
熄屏后摸屏仍有坐标，后端的双击判定就能接上。代价是熄屏期间显示链路不省电——recovery 是临时环境，可以接受。
`KEY_WAKEUP` 的处理保留：将来即使控制器进了手势模式也能唤醒。

真机验证点：亮屏后等自动熄屏（或按电源键熄屏），在完全黑屏状态双击；第一次点应只记下，第二次点亮并进锁屏。

双击第二版镜像：`port/skyward-plq110-0.6.0-ossi-20261213-dtap2.img`，104,857,600 B，
sha256 `90f20cddd36091ac8a03bee0bcaba7648da56c325c282152a0c26a6d19350740`，
ramdisk 89,839,288 B，`system/bin/recovery` 20,917,168 B（sha256 `d030b185…`）。

## 键盘：返回手势先收键盘；壁纸文件夹可以选

- **返回手势没走 `act()`**：边缘滑动结束时直接调 `self.back(now)`，绕过了 `Action::Back` 的分支，所以上一版加在
  `act` 里的「先收键盘」对手势不生效。现在手势也走 `act(Action::Back, now)`：第一下（手势或左上角箭头）只收键盘、
  页面不动，第二下才离开。
- **中文路径**：屏上键盘只有拉丁字母，中文文件夹名打不出来。壁纸页在文件夹框下面加了一行「选择文件夹」，
  进文件管理器（右下角圆形按钮变成 ✓），选好文件夹按 ✓ 即把该路径填回壁纸目录并立即读图；从文件管理器返回
  会清掉这次选择。这样 `/sdcard/壁纸` 这类中文目录不用打字。
- 离开文件管理器（返回）时清 `wallpaper_picking`，下次进文件管理器不会误显示「用这里」按钮。

键盘版镜像：`port/skyward-plq110-0.6.0-ossi-20261213-kb.img`，104,857,600 B，
sha256 `5510fff22e0c35f642af5beb1d3485f9ee14d29d9f8fd9fcaa21814888f5545b`，
ramdisk 89,839,782 B，`system/bin/recovery` 20,917,168 B（sha256 `a28d1463…`）。
UI 测试 450 通过，clippy 无警告。

## 键盘固定在屏幕底部，不再跟着页面走

屏上键盘是画在页面画布上的（`keyboard_hits` 把它画在画布 `m.h - keyboard_height` 处），页面一滚，
键盘就跟着升上去。现在：

- 点输入框进入打字时，页面回到顶部（键盘正好落在屏幕底部），并清掉正在进行的滑动。
- 键盘弹出期间**页面冻结**：背景拖动不再滚页，音量键也不再挪页；键盘按键、滚动条、翻页都不受影响。
  需要滚页时按返回收起键盘（第一下只收键盘）再滚。
- 测试：`the_keyboard_stays_at_the_foot_of_the_screen_while_the_page_is_dragged`（拖动后页面位置、
  键盘 q 键坐标都不变）、`every_keypad_fits_the_screen_it_is_drawn_on`（六个输入页的键盘都在屏内）。

固定键盘版镜像：`port/skyward-plq110-0.6.0-ossi-20261213-kb2.img`，104,857,600 B，
sha256 `17a099df0f0871ab51eb0146dc9faee140c903d7e4cc2cd016927e052bd1b734`，
ramdisk 89,839,954 B，`system/bin/recovery` 20,917,168 B（sha256 `fb4f6f6a…`）。
UI 测试 452 通过，clippy 无警告。

## 控制中心浅色卡片背板；中文输入进每个输入框

- **背板**：按截图改回 App 自己的浅色卡片——页面底色、磁贴一张白色圆角卡、亮度/振动两枚白色胶囊卡、设备状态一张白卡；
  不再强制暗色面板，也不再压暗下垫页面。磁贴仍是圆形、编辑仍是 ×/铅笔/勾/添加磁贴。
- **中文输入**：拼音输入法原来只在搜索页。现在每个输入框（壁纸目录、无线传输目录、下载地址、应用/模块搜索、首页标题）
  键盘上方都有同一根候选栏：右边「中/EN」开关，左边候选字，点候选把字写进当前输入框。输入框进入打字时的页面冻结
  和返回先收键盘都保持不变。
- 测试：`the_pinyin_works_in_every_field_the_keyboard_serves`（壁纸目录里打 zhong、选「中文」写进目录）。

浅色背板版镜像：`port/skyward-plq110-0.6.0-ossi-20261213-light.img`，104,857,600 B，
sha256 `3e7af6bb7e86de863d50eed8d11ba61ac8df09561f7a6fd42d2505d66eba451c`，
ramdisk 89,839,304 B，`system/bin/recovery` 20,917,168 B（sha256 `7be124f1…`）。
UI 测试 453 通过，clippy 无警告。

## 录屏按 glass 0.5.32 补齐

录屏本体（分辨率/画质/帧率/容器、AVI/MP4、边录边写 DCIM/Screenrecords、暂停/停止/拖动胶囊）之前已移植；
这次把 glass 上看得见的三处对齐：

- **录制页的滑动开关**：底下那颗「开始/停止录制」的点击行换成 glass 的滑动条——空着时「滑动以开始录制」，
  录着时「滑动以停止录制」（红色），滑到底才动作，和 AVB/清除数据的滑动一致。
- **控制中心加录屏磁贴**：磁贴目录里把「关于本机」换成「录屏」（摄像机图标，独立画的自绘 glyph），
  仍在默认显示的 12 枚里；录着时磁贴点亮。关于本机仍从首页设备卡进。
- **胶囊位置**：默认落在屏幕顶部居中（glass 录屏里的位置），仍可拖动，拖过就记住；录制页脚注补上
  「拖动胶囊可以换位置」。

录屏版镜像：`port/skyward-plq110-0.6.0-ossi-20261213-record.img`，104,857,600 B，
sha256 `0149b71b17118e4ea68a2438066acdc7d52ace6790b40cad382fa945eb3cda40`，
ramdisk 89,839,471 B，`system/bin/recovery` 20,917,168 B（sha256 `9702dcaa…`）。
UI 测试 453 通过，clippy 无警告。

## 控制中心尺寸对齐 glass

按 glass 0.5.32 的录屏帧量了一遍（636×1400 的帧是 1272×2800 的一半，1 帧 px = 0.667 dp）：

| 项 | glass | 我们（改后） |
|---|---|---|
| 左右边距 | 12 dp | 12 dp |
| 磁贴直径 | 57 dp | 56 dp |
| 磁贴行距 | ~100 dp | ~98 dp（行间留白 16→28 dp） |
| 亮/振胶囊高 | 43 dp | 44 dp（原 56） |
| 胶囊间距 | 32 dp | 32 dp（原 12） |
| 胶囊宽 | 168 dp | ~170 dp（左右再内缩 14 dp） |
| 设备状态卡高 | 90 dp | 90 dp（原 92，图标 40） |
| 时钟字号 | 40 dp | 40 dp（原 43） |

glass 的面板是“深色浮层 + 上方时钟 + 下方独立状态卡”，我们的浅色背板按截图保持页面卡片结构，只把这些尺寸对齐。

尺寸版镜像：`port/skyward-plq110-0.6.0-ossi-20261213-size.img`，104,857,600 B，
sha256 `433deb6747bec276878674e4ae7ac19d5963254a43a328323b4677eabe2bf786`，
ramdisk 89,839,599 B，`system/bin/recovery` 20,917,168 B（sha256 `61d25966…`）。
UI 测试 453 通过，clippy 无警告。

## 控制中心松一点；预览按 480dpi 出

- 尺寸仍按这台机器的 480dpi（`devices/PLQ110.toml`：1272×2800，density 480）。
- 垂直排布放松：时钟下到磁贴卡之间 18→24 dp；磁贴卡底到胶囊 10→30 dp（原先胶囊还压在卡片上 2 dp）；
  胶囊底到设备状态卡 14→22 dp；编辑态“添加磁贴”到胶囊 2→16 dp。
- `skyward-preview` 新增 `--device <toml>`，可以直接按机身配置（宽高/密度）渲染预览。
- 480dpi 预览图：`port/preview/control-480-spaced.png`（1272×2800）。

松一点的镜像：`port/skyward-plq110-0.6.0-ossi-20261213-space.img`，104,857,600 B，
sha256 `bc2dc32cb7279ed81c816bc22f42037d039a72fd3ca6b8bf19bf86f3e82885ee`，
ramdisk 89,839,625 B，`system/bin/recovery` 20,917,168 B（sha256 `1287af97…`）。
UI 测试 453 通过，clippy 无警告。

## 时钟松开、胶囊加整块背板

- 时钟块：时钟字号 40 dp 的实际行高按 `title_px*1.25 + 6 dp` 走，日期和 Skyward 各留 5 dp；三行不再贴在一起。
- 胶囊：两枚胶囊下面加了一块白色背板卡，左右边缘与上方磁贴卡、下方设备状态卡完全对齐（同一 `left..right`）；
  胶囊改画在背板里，轨道用浅灰（switch_off），左右内缩 16 dp、中间缝 28 dp，背板上下留 14 dp。
- 480dpi 预览：`port/preview/control-480-plate.png`。

背板版镜像：`port/skyward-plq110-0.6.0-ossi-20261213-plate.img`，104,857,600 B，
sha256 `650adaa87dcfa3b968ee5f2f5a5c9a0b05e8c5704e48bbe6b7f680ea12988ba7`，
ramdisk 89,839,614 B，`system/bin/recovery` 20,917,168 B（sha256 `3ee3653a…`）。
UI 测试 453 通过，clippy 无警告。

## 高级页加上无线传输、网络下载、录屏

按截图里圈的三项，在高级页（“高级”）的列表里补上：

- 终端（原有）
- **无线传输**（蓝色地球，进 Serve 页）
- **网络下载**（绿色地球，进 Fetch 页）
- **录屏**（橙色摄像机，进 Record 页）
- 修复 SELinux 上下文（原有）

顺序参照截图（Serve/Fetch 在终端之后，录屏在修复上下文之前）。测试：
`advanced_keeps_the_tools_that_were_asked_for` 检查这五项都在；路线测试也补了
(Advanced → Serve/Fetch/Record)。480dpi 预览：`port/preview/advanced-480-tools.png`。

工具版镜像：`port/skyward-plq110-0.6.0-ossi-20261213-tools.img`，104,857,600 B，
sha256 `de0896c722b4e1b9ff3b21f4ce113a0c8c0ac2a73042cd3646a3837f82032a6a`，
ramdisk 89,839,847 B，`system/bin/recovery` 20,917,168 B（sha256 `9b5a073a…`）。
UI 测试 453 通过，clippy 无警告。

## 文件管理的芯片栏（第一版）

按截图在文件管理页的路径条下加了两行胶囊：

- **位置**：内部存储（`/`）、sdcard（`/sdcard`）、SD 卡（`/mnt/media_rw`）、U 盘（`/mnt/usb`），点一下换根目录并读；
  当前所在的根用淡黄底标出。
- **排序**：名称/修改时间/类型，点一下循环；升序 ↑/降序 ↓；混合排列/文件夹置顶。
  排序真正生效（`files::order` 把显示顺序排好，打开/长按按显示位置回找原条目）；没点过排序前保持读到的顺序。
- 选择文件页（Serve/壁纸挑文件夹）只显示位置那一行，和截图一致。
- 多选（批量复制/移动/删除）还没做：那要后端把删除/复制改成一次处理多个文件，下一版补。
- 480dpi 预览：`port/preview/files-480-chips.png`。

芯片版镜像：`port/skyward-plq110-0.6.0-ossi-20261213-chips.img`，104,857,600 B，
sha256 `220bce9d7c5d8b6d3162b1ae896b3f019da188be56c362fcf38511be4984d807`，
ramdisk 89,846,943 B，`system/bin/recovery` 20,917,168 B（sha256 `3b98dbbd…`）。
UI 测试 453 通过，clippy 无警告。

## 文件管理：多选与批量操作

- 芯片栏补回「多选」。进入后每行右侧是勾选圈（选中的实心蓝底白勾，未选空圈），点行只勾选/取消，不开文件；
  底部换成操作条：**全选 / 复制 / 移动 / 删除**。
- 复制/移动：把选中的绝对路径放进 clip，退出多选；导航到目标文件夹后底部条变成「复制到此处/移动到此处」，
  一次把整组交出去。后端 `Effect::Paste`/`FileTask`/`filework::Task` 的 from 从单个改成列表，
  `skyward_files::copy/move_into/delete` 本来就收切片，名冲突仍走原来的冲突页（选择作用于整组）。
- 删除：第一次点「删除」只进入待确认，再点一次才发出 `Effect::Delete(Vec<...>)`；后端 `Delete` 也改成列表，
  一个 worker 一次删完。
- 排序列的显示顺序问题一并修了：行画布现在按 `files::order` 取条目（之前排序后可见行与点击目标会错位）。
- 测试：`several_entries_are_picked_at_once_to_copy_or_delete`（勾选两条、复制成 clip、全选、两次删除确认）；
  UI 测试 454 通过，clippy 无警告。
- 480dpi 预览：`port/preview/files-480-multi.png`。

多选版镜像：`port/skyward-plq110-0.6.0-ossi-20261213-multi.img`，104,857,600 B，
sha256 `0aa28372206bacfa6216e3a717836edb979c4e2432bcadd798f83c561353381d`，
ramdisk 89,849,202 B，`system/bin/recovery` 20,917,168 B（sha256 `6e97f825…`）。

## super.img 刷写提速

- **super 不再写后读回校验**：`Place::Single` 里只有 `super` 跳过读回（镜像签名在写之前已经验过，bootloader 启动时还会再验；
  写错误仍由 write 报）。其余分区（boot、逻辑分区等）保持写后读回比对。super 的耗时因此少掉整整一遍读。
- **缓冲 1 MiB → 4 MiB**：`image::write` 的 CHUNK 提到 4 MiB，少四分之三的 read/write 调用，FUSE/压缩镜像源读也更顺。
- **零填充走 BLKZEROOUT**：AVB 尾块前的那段零空隙不再用 4 MiB 缓冲逐块写，直接让内核按 512 对齐整段清零；
  内核不支持时自动回退到写零。
- **只校验真正有数据的段**：非零 fill 段照常参与哈希与读回；零填段跳过读回（它由内核清零，不是镜像内容）。
- 测试：`a_write_can_skip_the_read_back`（verify=false 只计写入、数据仍写对）、稀疏镜像的既有测试保持通过；
  skyward-install 140 项、UI 454 项全过，clippy 无警告。

提速版镜像：`port/skyward-plq110-0.6.0-ossi-20261213-flash.img`，104,857,600 B，
sha256 `0e401c4986c7f29018d8c76ba6e569fa0a8f366f91f2afe3c723e918af876780`，
ramdisk 89,850,813 B，`system/bin/recovery` 20,917,168 B（sha256 `e26fcfdd…`）。

## 进场动画与 data 解密动画

- **进入 recovery 的启动动画**：`Pages::begin()` 最前面先播 24 帧（30 ms/帧，约 0.7 s）：屏幕底色上居中「Skyward」字标，
  下面一圈 8 个圆点绕圈点亮；期间背光先提到 55%，播完再交给正常的首帧。动画走 KMS 的 present/settle，
  不占 UI 的帧循环。
- **data 解密动画**：解密页在 `Data::Closed` / `Data::Opening`（正在读锁、正在打开分区）时，锁图标外面一圈 8 点
  随时间转动（亮的两点跟一圈），相位来自新的 `state.anim` 帧时钟；`deadline` 在这两个状态下持续要帧，
  打开完成/失败/进入锁屏输入后自然停下。
- `state.anim` 在每帧 `compose` 开头写入，供页面做逐帧动画（以后别的页面也能用）。

动画版镜像：`port/skyward-plq110-0.6.0-ossi-20261213-anim.img`，104,857,600 B，
sha256 `cd797c54c9cfd87499ec3e218e50ba172bcb16e1bce7f9d1941c724b37264e5f`，
ramdisk 89,852,191 B，`system/bin/recovery` 20,917,168 B（sha256 `9f7f7667…`）。
UI 454 项、install 140 项测试全过，clippy 无警告。

## 锁屏也显示状态栏

锁屏拉起时（`Screen::Lock` 盖在页面上的那条路径）之前只画锁屏页面、不画状态栏，而上游的状态栏是每页都画的。
现在 `compose_lock` 画完锁屏画布后，按当前页面同样的 `bar(clock, info)` 画一条状态栏，固定在屏幕顶部（锁屏上滑时它不动）：

- 有壁纸时用白色（和锁屏上的大时钟同色）；
- 没有壁纸时用主题的 `pal.status`；
- 内容照旧：时间、槽位、data 锁、电量、温度。

启动时直接落在锁屏（没有下垫页面）的那条路径本来就有状态栏，现在两条路径一致。
lockbar 版镜像：`port/skyward-plq110-0.6.0-ossi-20261213-lockbar.img`，104,857,600 B，
sha256 `872060753581880b5e1ff8978b0970c68e3e02a4409b7d1b51bcced7a1189fc0`，
ramdisk 89,852,263 B，`system/bin/recovery` 20,917,168 B（sha256 `d3786947…`）。
UI 454 项测试全过，clippy 无警告。

## A 阶段（一）：文本框光标放到手指处

上游 v0.6.1 `5ff1679` 的光标行为，先在我们的文本框上落地（编辑器那部分下一小步）：

- 点一下/在文本框上滑动，光标落在手指处：`App::touch` 用 `Frame.text_field` 记录的字段卡片矩形，
  按字符宽度把 x 换算成字符下标（会算上文本过长时左边被裁掉的部分）。
- 字母、空格、退格、拼音选词都从光标处插入/删除（`insert_typed`/`erase_typed`，state 新增 `caret`）。
- 光标画在它的位置上（`text_field_at`），文本超出宽度时从左边裁，光标跟着走。
- 六个输入页（壁纸、无线传输、下载、应用/系统应用、模块、首页标题）都把字段矩形放进 Frame；
  进字段时光标到末尾；重命名、解密、搜索进入时也把光标放到末尾。
- 测试：`a_letter_lands_where_the_caret_is_put`（左侧点一下→插到 a 前，退格删光标前一个）；
  UI 455 项全过，clippy 无警告。

A 阶段还剩：编辑器的点击/滑动光标、以及上游的行排版细节（line.rs）。
光标版镜像：`port/skyward-plq110-0.6.0-ossi-20261213-caret.img`，104,857,600 B，
sha256 `9f2e4c1d3daed9ca23a937db444ec851a7eb5e109dd5c835709f8fe76721aa51`，
ramdisk 89,856,210 B，`system/bin/recovery` 20,917,168 B（sha256 `6f133302…`）。

## A 阶段收尾：编辑器的滑动光标

编辑器原来点一下能放光标（`place_caret`），这次补上**沿文本滑动**：在编辑器卡片上横向拖动时，光标跟着手指走；
上下拖动仍然滚页。条件限定为 `action` 为空、无边缘手势、横向位移大于纵向和阈值，不影响返回手势和滚动。

A 阶段到此完成：文本框点击/滑动定位 + 编辑器滑动定位。UI 455 项测试全过，clippy 无警告。

A 收尾镜像：`port/skyward-plq110-0.6.0-ossi-20261213-caret2.img`，104,857,600 B，
sha256 `883b26a2903e57b281ddc902db2ee0b736353f338ba75d5a387789f6def383df`，
ramdisk 89,856,278 B，`system/bin/recovery` 20,917,168 B（sha256 `dfc897d1…`）。

## B 阶段（一）：0.6.1 核心 API 的第一批

- `widgets::Trail::CheckValue(&str, Option<bool>)`：行尾灰色数值 + 勾选，供清除页显示每块占用的空间；
  含 `trail_room` 与数值/勾选的绘制。
- `state::Missing`：恢复启动时没能打开的部件（振动、背光、设置、设备信息）。
- `prefs::Log` / `LOGS` / `LogSources`：日志选择页要用的日志种类和当前可读性。
- `Confirm::DeleteEntries`：文件页多选的滑动确认；`confirmed` 里把选中的路径一次性删掉。
- UI 455 项测试全过，clippy 全绿。

B 下一批：`Frame.menu` + `Menu` 卡（圆角按钮菜单）、新版 `backup.rs`（`BackupField`/`LeftOut`/`Naming: Line`）
接我们的备份页、`LogSources` 的读取与 `Effect::ReadLogSources`。

## B 阶段（二）：菜单卡

- `frame::Menu`（画布、屏幕左上角位置、屏幕坐标的选项）与 `Frame.menu`；
- `compose_page` 在页面、状态栏、toast、电源菜单之后把菜单卡贴上去；
- `App::touch` 里菜单优先：点到某个选项就按它，点到别处把菜单收起来（清掉缓存帧里的 menu 并标脏）。
- UI 455 项测试全过，clippy 全绿。

下一步：新版 `backup.rs`（`BackupField`/`LeftOut`/`Naming: Line`）接备份页，以及 `LogSources` 的读取与 `Effect::ReadLogSources`。

## B 阶段：备份页升级的前置依赖

查看上游 0.6.1 的 `backup_name` 页后发现，备份命名/留空清单（`BackupField`/`LeftOut`/`Naming: Line`）依赖
上游更晚的 `widgets::TextField` 结构（字段返回 `text`/`caret`/`rect`，文字用 `Line` 排），而不是我们现在的
`(below, caret)` 元组 + String 模型。`Frame.fields` 也是随那套一起来的。

所以 B 的顺序调整为：

1. `line.rs` + `widgets::TextField`（字段结构体、行内排版、光标定位）——把 A 里暂缓的“行排版细节”补齐；
2. 备份命名页 + `BackupField`/`LeftOut`/`Naming`（接新字段结构）；
3. `LogSources` 的读取与 `Effect::ReadLogSources`；
4. C 的清除/恢复出厂/日志页。

当前树干净、可编译（菜单卡已提交 `20963ce`）；下一步从 1 开始。

## B 阶段（三）：Line 与 TextField 结构

- `crate::line::Line` 其实早就在树里（编辑器用的行排版），但 `line.rs` 没在 `lib.rs` 里声明，一直是孤儿文件；
  现在 `pub mod line;`，它自带的 8 项测试也跑起来了。
- `widgets::TextField { bottom, caret, text }` + `text_field_line(c, t, f, top, &Line)`：按 `Line` 的光标位置画字段、
  返回结构体（供备份命名页这类新版页面用）。底层仍走我们的字符串字段实现，行为与 A 阶段的光标一致。
- UI 测试从 455 增至 **463 项**全过，clippy 全绿。

下一步：备份命名页（`BackupField`/`Naming`/`LeftOut`）改用 `text_field_line`，再接 `LogSources`。

## B 阶段（四）：备份命名的类型

- `backup.rs` 新增 `BackupField`（名字/备注）、`Naming`（用 `line::Line` 承载两行、记着字段与被命名的备份）、
  `LeftOut`/`LeftOutWhy`/`LEFT_OUT_KINDS`（备份时没读到的文件及原因）和 `label()`（去掉首尾/重复空白，空则无）。
- `state.naming` 挂上，默认无。
- UI 463 项测试全过，clippy 全绿。

下一步：命名页 UI（两个 `text_field_line` + 键盘 + 保存）、`Held` 的 name/note/left_out 字段，
以及后端 manifest 的读写与 `TypeIntoBackup`/`SaveNaming` 动作。

## B 阶段（五）：备份列表的名字与备注

- `Held` 增加 `name`/`note`，后端 `held()` 从 manifest 的 `name`/`note` 填进来；备份列表/详情可以显示用户给备份起的名字和备注。
- 测试里的 Held 构造同步补字段。
- UI 463 项测试全过，clippy 全绿。

下一步：命名页 UI（两个 `text_field_line` + 键盘 + 保存），以及后端把新名字/备注写回 manifest。

## B 阶段（六）：备份命名页

备份存好后自动进“命名备份”页，可以把名字和备注写进这份备份：

- `Screen::BackupName` + `pages::backup_name`：名称/备注两个 `text_field_line`，键盘“保存”；
- 进入：`backup_ended(BackupEnd::Saved(folder))` 记住文件夹、把 `naming` 置好并打开该页；
- 输入：`TypeIntoBackup(Name|Note)` 切换字段，按键直接写进 `Line`（含 Shift/退格/空格），Enter/保存 = `SaveNaming`；
- `SaveNaming` → `Effect::NameBackup { folder, name, note }` → 后端 `skyward_backup::Manifest::call(folder, name, note)`
  （读 manifest、写回、原子替换），成功后重新查找备份，列表显示名字；失败 toast 原样报错。
- 测试 `a_saved_backup_asks_for_its_name_and_note`（存好→命名页→输入 My backup→Enter 产生效果并返回）；
  UI 464 项全过，clippy 全绿。

命名版镜像：`port/skyward-plq110-0.6.0-ossi-20261213-naming.img`，104,857,600 B，
sha256 `7e8ccd9e9a28b20a2a59259d501e2382394cc5deb7830107be879993a211542f`，
ramdisk 89,864,052 B，`system/bin/recovery` 20,917,168 B（sha256 `9729004c…`）。

## B 阶段（七）：备份留空清单

- `Held` 增加 `left_out: Vec<LeftOut>`；后端 `held()` 把 manifest 每个 part 的 `unread` 映射成
  `LeftOut { path, why: NoKey/Changed/Failed(said) }`，备份列表/详情可以告诉用户哪些文件没进备份、为什么。
- UI 464 项测试全过，clippy 全绿。

下一步进 C：先换掉我们旧的日志页（上游的选择页 + `log_sources` + `Effect::ReadLogSources`），
再接清除/恢复出厂的新布局；我们的控制中心、文件管理、录屏、锁屏页面保持不动。

## C 阶段（一）：日志页四种日志

- `state.logs` 从 2 项扩到 4 项，新增 `log_sources`（logd 在跑、pstore 里保留的内核记录数）；
- `Effect::ReadLogSources`：打开日志页时读 `/dev/socket/logdw` 与 `/sys/fs/pstore/dmesg*`，`App::log_sources_read` 写回状态；
- 日志页按 `logs_offered()` 列出恢复/内核/系统/上次启动四种，勾选沿用 `logs[k]`；设置里的两项旧记录读回时，后两项默认勾上。
- UI 464 项测试全过，clippy 全绿。

日志导出后端目前仍只处理恢复/内核两种；系统日志（logcat）与上次启动（pstore）的导出是下一步。

日志版镜像：`port/skyward-plq110-0.6.0-ossi-20261213-logs.img`，104,857,600 B，
sha256 `7bf34693b8190daac936c5c204f5458dd2cdb77dea882c78dd3be37bb81cf600`，
`system/bin/recovery` sha256 `01c756e9…`。

## C 阶段（二）：系统日志与上次启动的导出

- `Effect::ExportLogs` 增加 `system`/`last_start`；导出动作按 `logs_chosen()`（实际可读且勾选的）算四项，
  不再只看前两项。
- 后端 `export_logs`：系统日志跑 `logcat -d` 存 `system.log`（logd 不在时如实报错）；
  上次启动按名字排序拼 `/sys/fs/pstore/dmesg*` 存 `last-start.log`（没有记录则报“上次启动没有留下记录”）。
- 日志导出测试按新字段更新；UI 464 项全过，clippy 全绿。

日志版镜像（v2）：`port/skyward-plq110-0.6.0-ossi-20261213-logs2.img`，104,857,600 B，
sha256 `6c50e4dfb0b5c4339865424e3b49403bf1b923f173257119107deb74a232eb3c`，
ramdisk 89,867,730 B，`system/bin/recovery` sha256 `2ed1e95b…`。

## C 阶段（三）：清除页显示每块占用

- `Sizes { data, media, cache }`（`Option<u64>`）与 `Sizes::of(w)`：All/AppData/AppCaches/SystemCaches/Art/Logs/Updates
  算 data，Media 算 media，Cache 算 cache；`state.sizes` 默认全无。
- `Effect::MeasureWipe`：打开清除页时后端用 `statvfs` 取 `/data`、`/data/media`、`/cache` 的已用字节，
  `App::wipe_measured` 写回；`wipe_row` 的行尾改成 `Trail::CheckValue`，显示各自占用（没量到就留空）。
- 测试 `the_wipe_page_shows_what_each_part_takes`；UI 465 项全过，clippy 全绿。

清除版镜像：`port/skyward-plq110-0.6.0-ossi-20261213-sizes.img`，104,857,600 B，
sha256 `c78bdc2c3be5aff43a9b24ed610852504bbd8826e5023841a00d07899d468894`，
ramdisk 89,868,787 B，`system/bin/recovery` sha256 `bba736c5…`。

## C 阶段（四）：清除媒体时保留备份

- `state.keep_backups`（默认开）+ `Switch::KeepBackups`；清除页在“媒体”行下面，若内部存储里有备份，
  多一行“保留备份”开关（副标题显示 Skyward/backups 里的份数）。
- `wipe::parts(...)` 多带 `keep_backups`；`Parts` 里记住它，`Step::Media` 走
  `clear_keeping_backups`：列出每个用户存储的条目，删除除 `Skyward/backups` 以外的所有东西
  （`Skyward` 里除 `backups` 外也删），再走原来的 `skyward_files::delete`。
- 关掉开关就仍是整目录清；UI 465 项测试全过，clippy 全绿。

保留备份版镜像：`port/skyward-plq110-0.6.0-ossi-20261213-keep.img`，104,857,600 B，
sha256 `5c6ed4aecef5a278b975769cb7c0e5a51035348e604caf3cfbbc26834da0bb06`，
ramdisk 89,870,638 B，`system/bin/recovery` sha256 `f751d115…`。

## C 阶段（五）：恢复出厂设置页

- `Keep { Storage, Backups, Nothing }` + `state.reset_keep`（未选前为空）。
- 清除页顶部的“全部数据”行改为入口，打开 `Screen::FactoryReset`：三行选择（保留内部存储 / 只保留备份 / 全部清除），
  行尾勾选；底部确认滑块；没选就滑会提示“先选择保留什么”。
- `Effect::FactoryReset { keep }`：
  - `Nothing` → 原来的 `reset_asked`（整机恢复出厂，含“系统起不来”页那条路径）；
  - `Storage` → 只清应用数据/应用缓存/系统缓存/ART/日志，媒体留着；
  - `Backups` → 同上再清媒体，但 `keep_backups` 强制为真，`Skyward/backups` 留下；
  两者都走 `parts_wipe_with`（`wipe::parts` 的显式 `keep_backups` 版本）。
- “系统起不来”页仍走 `Keep::Nothing`；分割屏/路由/测试同步更新。
- UI 465 项测试全过，clippy 全绿。

恢复出厂版镜像：`port/skyward-plq110-0.6.0-ossi-20261213-reset.img`，104,857,600 B，
sha256 `bcd3903aca94e14a348626402abdf4fea9908e28474045970bacfb553ce6729a`，
ramdisk 89,872,984 B，`system/bin/recovery` sha256 `945c31a5…`。

## C 阶段（六）：安装未完成时挡住重置

- 恢复出厂页在安装没完成时把脚注换成“有安装还没完成，完成后才能重置”；
- 确认滑块在 `install` 不是 Idle/Finished 时拒绝并发 toast，不再开始清除；
- 测试 `a_reset_waits_for_an_install_to_finish`；UI 466 项全过，clippy 全绿。

安装挡住版镜像：`port/skyward-plq110-0.6.0-ossi-20261213-hold.img`，104,857,600 B，
sha256 `4b1330033acc0b1164fd1cf5030b58ac36e29fd39fdd833b0c870b452ddb6e79`，
ramdisk 89,873,269 B，`system/bin/recovery` sha256 `31fcf9c6…`。

上游的 `reset_unfinished`（清到一半重启后接着清）仍未做：需要在 misc/bcb 记重置进度并在启动时恢复。

## C 阶段（七）：重置中断后接着做（reset_unfinished）

- 重置开始时（`Effect::FactoryReset { keep }`）往 misc 的 BCB 参数里写 `--skyward-reset=storage|backups|nothing`，
  不改 `boot-recovery` 命令本身；`reset_marked()` 下次启动读回。
- `Pages::begin` 在启动动画之后、按 BCB 请求分派**之前**检查标记：有就按记录的 keep 直接起
  `parts_wipe_with`/`factory_reset`（`start_reset`），首帧落在 Erase 页，跳过首页/锁屏。
- 清除成功时原来的 `bcb::clear` 条件扩成 `reset || 标记在`，即清掉标记；中途断掉则标记留着，下次接着清。
- “系统起不来”页的 `Keep::Nothing` 仍走 `reset_asked`（保持原行为）；分割屏/页面/测试不受影响，clippy 全绿。

续做版镜像：`port/skyward-plq110-0.6.0-ossi-20261213-resume.img`，104,857,600 B，
sha256 `76ccba552ce9a89055776f8c132a61e8a9bbb4a48f4e974890d72e321e62571a`，
ramdisk 89,873,772 B，`system/bin/recovery` sha256 `abcabef5…`。

注意：这一版改到了启动路径（BCB 读写 + begin 分派），需要在真机上验一次“重置中重启→接着清”和正常启动。

## B 收尾：恢复页显示留空清单

- 备份详情/恢复页在内容列表下面多一段“未进备份的文件”：最多列 6 个，副标题写原因
  （无密钥 / 备份时变了 / 读取失败的原文），超过 6 个补一行“还有 N 个”。
- 数据来自 `Held.left_out`（上一批从 manifest 的 `unread` 映射），无需后端改动。
- UI 466 项测试全过，clippy 全绿。

留空版镜像：`port/skyward-plq110-0.6.0-ossi-20261213-leftout.img`，104,857,600 B，
sha256 `177971fb0fdcda08f90cc17fb0f7100b283642570acf8ff4592c1a21a8a36d6c`，
ramdisk 89,874,051 B，`system/bin/recovery` sha256 `09076f1f…`。

- 合并上游 0.6.1（`fdabdfe`/`99785c2`）；版本 `0.6.1-ossi`。上游 0.6.1 的 wipe 重置
  流程用新 `Work::Reset`，本移植旧 UI 仍走原 wipe 页面；图像改名为 `0.6.1-ossi`。

## D 阶段（一）：任务页与后台任务（参照 glass 的 Tasks）

- 新增 `Screen::Tasks`（「任务 / 任務 / Tasks」）：列出正在进行的任务——安装、备份、恢复、
  分区操作、文件操作、重新标记、Skyward 更新——每行带进度，点一行回到它自己的页；
  下面一段「上一次」写上次安装/清除的结局（完成、没完成、可能写坏的分区）。
- 后台任务：写数据之后的任务离开页面**不再停下**。安装的写入/脚本/刷分区/装第二系统、
  备份与恢复、分区操作、文件操作、重新标记、Skyward 下载与写入，返回后仍在原页继续；
  从「任务」页或首页设备卡的「任务」行回去看。还没写任何东西的阶段（等电脑、读包、
  校验签名、等确认、等分区选择、打开 data）仍按原样：离开即停，USB 交回 adb。
  rescue 的页面离开仍结束会话，只有它要求的擦除会跑完。
- 首页设备卡多一行「任务 · N」，只有在有任务进行时出现；高级页第一行也是「任务」。
- 上次安装的结局在离开安装页后保留（不再回到 Idle），「任务」页据此显示。
- UI 470 项测试全过（新增 4 项任务页测试），clippy 全绿。

任务版镜像：`port/skyward-plq110-0.6.1-ossi-20261213-tasks.img`，104,857,600 B，
sha256 `dddc650fbe691b6cf40a67405bc52c046f41b423eae8ba2f8180ee2753b39366`，
ramdisk 89,889,462 B（cpio 159,431,528 B，1252 项，文件表与 glass 一致），
`system/bin/recovery` sha256 `45928510202890317dd54dc4a8ceb6a64b351b59da0668fc3ac389c1d8fb2763`。

注意：这一版改了导航与任务的生命周期，要在真机上验一次「安装写到一半返回→从任务页回去」
「备份中返回→备份继续」「刷分区中返回→任务页显示进度」。

## D 阶段（二）：控制中心改成 glass 的深色浮层

照实机照片（两张：普通态/编辑态）重画控制中心：

- **时钟不在面板里**：时钟、日期（同一行，日期在时钟右侧）、Skyward 都写在**下面那一页**上，
  铅笔（编辑中是蓝色对勾）在右上角；用下面那页的墨色，浅色主题是深字、深色主题是白字。
- **面板是一块浮层**：左右各内缩 12 dp、四角 20 dp 圆角、带 26 dp 投影，只画到设备状态卡下沿；
  磁贴、亮度/振动胶囊、设备状态卡都画在面板里，磁贴不再垫卡片。面板外照常露出下面那页。
- **配色不跟主题走**：面板 `#121217`、卡 `#1F1F26`、轨道 `#2E2E38`；强调色仍用用户选的。
- **合成方式**：面板从“不透明贴图”改成带 alpha 叠在下面那页上（`Canvas::lay`），页面顶部的
  时钟区留透明；`compose_control_panel` 不再自己裁圆角。
- 磁贴有状态时名称补后缀（「无线传输 · 已开」），过长按格宽自动缩字号。
- 测试 471 项全过（新增一条“面板浮在下面那页上”的合成测试：面板下方像素等于下面那页，
  面板内像素不等于它），clippy 全绿。
- 预览：`port/preview/t4-control-light.png`、`t5-control-dark.png`、`t6-control-light-edit.png`。

浮层版镜像：`port/skyward-plq110-0.6.1-ossi-20261213-glasspanel.img`，104,857,600 B，
sha256 `a816d9b690468a32e6ea3d018ac382d4129acf7e546efaebe6738e9733d971e4`，
ramdisk 89,890,218 B。

注意（真机看）：① 浅色壁纸/浅色主页上时钟的可读性（现在用下面那页的墨色）；② 面板投影在
恢复镜像的 RGBX 面板上是否发灰；③ 拖拽收放面板时的帧率（面板合成从拷贝变成了逐像素混合）。

## D 阶段（三）：以 glass 镜像为基线

- 先核了底：glass 的 ramdisk 与我们的镜像有 1138 个文件逐字节相同，只有 7 个不同
  （`system/bin/recovery`、`skyward/system-init`、`skyward/device.toml`、`init.rc`、
  `skyward-mtp.rc`、`prop.default`、`7za` 链接）。所以“以 glass 为基线”的差别都落在这 7 个上。
- packer 现在能拿**任意一张 recovery 镜像**打底：`Ramdisk::put` 覆盖基底已有的文件（不再报
  “already in the ramdisk”），新参数 `--keep <ramdisk 路径>`（可重复）让某个文件保持基底原样。
- 构建脚本新增：`BASELINE=<img>`（换基底、跳过 stock 校验）、`CONFIG=<toml>`（设备配置）、
  `KEEP=a,b`、`BINARY=`/`SYSTEM_INIT=`（带现成的二进制，不重编）。
- 出了两张，都从 glass 的 ramdisk 打底：
  - **① glass 打底 + 我们的二进制**：`port/skyward-plq110-0.6.1-ossi-glassbase.img`，
    sha256 `a372f527e96cd56d67b8ca8c739407fad14ce367949965fd7f202fcd22cfdf27`，ramdisk 89,883,010 B。
    与 glass 不同的只有 5 个文件：`recovery`（我们的，21,299,328 B）、`system-init`（我们的）、
    `init.rc`（关 phoenix）、`mtp.rc`（我们的）、`prop.default`（我们改的）；
    `skyward/device.toml` 是 glass 原样的 11,477 B（硬件配置以 glass 为准）。
  - **② glass 原样 + 只改 init.rc**：`port/skyward-plq110-0.5.32-glass-fixed.img`，
    sha256 `d70c3b233683918397773b02c53118e7b3e7885b682bc513b1c5da7eac5e76a9`，ramdisk 84,918,729 B。
    二进制、system-init、device.toml、mtp.rc、prop.default 都是 glass 的，只把 OPLUS 的
    `phoenix_recovery` 关掉（它会从启动起算五分钟然后重启手机）。
- 刷机顺序建议：先 ②（几乎就是 glass，验证刷写与启动），能进再 ①（看我们的二进制在 glass 的
  配置/启动脚本下能否起来）。① 若起不来，用 `adb logcat`/`dmesg` 或 `/cache/recovery/last_log`
  抓日志，再决定是回退到 glass 的配置项还是改二进制。
- 测试：`skyward-bootimg` 7 项、`skyward-pack` 11 项全过，clippy 全绿。

## D 阶段（四）：上游已并到 0.6.2-ossi，镜像改在 glass 基线上

- **上游核对**：GitHub 上 `kirklin/skyward` 的 main 停在 `99785c2`（`chore(github): add issue forms…`，
  v0.6.1 之后没有新提交）；本地 `git merge-base --is-ancestor origin/main HEAD` 通过，即 0.6.1
  已经全部并进来了，没有更新的源码可并。
- **版本**：`Cargo.toml` 的 workspace 版本 `0.6.1-ossi` → `0.6.2-ossi`，镜像里 About 页读作
  `Skyward 0.6.2-ossi`（`skyward_info::VERSION` 由 `CARGO_PKG_VERSION` 来）；构建脚本默认输出名
  也改成 `skyward-plq110-0.6.2-ossi.img`。
- **镜像**：`port/skyward-plq110-0.6.2-ossi.img`，104,857,600 B，sha256
  `e307c6c93ea29b9b34f63ee85fac76304d3a81aa1c6fc6219ca84e61cc1c440e`，ramdisk 89,878,778 B。
  基底是 glass 的 ramdisk（`BASELINE=skyward-plq110-v0.5.32-glass.img`），
  `skyward/device.toml` 用 glass 原样的 11,477 B；`system/bin/recovery`（21,296,440 B）、
  `skyward/system-init`、`init.rc`（关 phoenix）、`mtp.rc`、`prop.default` 是我们的。
  与 glass 相比仍只有 5 个文件不同，文件表逐项一致。
- 测试：UI 471 项全过，clippy 全绿（`skyward-ui`/`skyward-pack`/`skyward-bootimg`）。

刷机：这张就是「glass 基线 + 0.6.2-ossi 源码」的正式镜像；此前那张 `0.5.32-glass-fixed`
（只改 init.rc、二进制还是 glass 的）留着做对照。

## 锁屏状态栏电量图标变暗

- 原因：锁屏状态栏的时钟和图标用 `ink`（有壁纸时白色），但电池/充电闪电用的是**主题**的 `BatteryInk`；
  锁屏用的是浅色主题，电池墨色是深色（黑，带透明度），压在壁纸上就显得暗。
- 修复：锁屏有壁纸时，状态栏改用深色主题来画电池与闪电（`Theme::dark`，其 BatteryInk 是为壁纸采样的白色），
  其余时钟/图标仍用传入的白色 `ink`；没有壁纸时仍用页面自己的墨色（深色）。
- UI 测试全过，clippy 全绿。

电量版镜像：`port/skyward-plq110-0.6.0-ossi-20261213-battery.img`，104,857,600 B，
sha256 `45d2106a2f9ba1f39b47ee6b65b8dd73b19803ee2e9cf9e0f797573a8835d9d7`，ramdisk 89,885,625 B。

## anim + 0.6.1 基线：四项功能回来

基线 `anim-merged` = `8ac1ec2`（anim 主线 + 上游 0.6.1，版本 0.6.1-ossi）。在这一基线上补回：

- **锁屏状态栏**：基线已含（9b0701b，锁屏保留状态栏）；
- **控制中心 480dpi**：aa8f02c，控制中心面板按 480 排版（整机仍是设备密度 560）；
- **任务页入口**：261d78a（任务页，含任务在离开页面后继续）+ 9270aac（首页 @tools 的“任务”入口）；
- **电池白色墨色**：f9f8304，锁屏壁纸下电池用浅色墨，不再压暗。

UI 470 项测试全过，clippy 全绿。

四项功能版镜像：`port/skyward-plq110-0.6.1-ossi-anim4.img`，104,857,600 B，
sha256 `9136baaa06a63405ca3be9b95f47b285f929840cb5249e9e1a8ea6d1c177739d`，ramdisk 89,890,982 B，
`recovery` sha256 `5eedc102…`。

## 录屏：设置能保存，胶囊不再压摄像头

- **设置保存**：录屏的分辨率比例/画质/帧率/容器原来只在内存里，重启就回到默认；
  现在进 `settings.json` 的 `record_scale/record_quality/record_fps/record_format`
  （`Settings::of`/`apply`，serde 缺省与 `Record::default` 对齐 2/1/1/0），由已有的 Keeper 写 /metadata。
- **胶囊位置**：默认 y 从 `12dp`（状态栏/前摄孔里）改为 `bar_bottom + 8dp`，拖动下限也抬到状态栏下，
  胶囊不会再落到前摄孔下面点不到。
- UI 470 项测试全过，clippy 全绿。

录屏两修版镜像：`port/skyward-plq110-0.6.1-ossi-record.img`，104,857,600 B，
sha256 `50cd4e98a8bf9f1bf31468f391cfb9cfbb2e12b96c1898397dcb22f4e5188096`，ramdisk 89,892,257 B，
`recovery` sha256 `57ed9706…`。

## 17series 修复落位（v0.5.50 / v0.5.46）

- **v0.5.50 第二空间 999**：基线里已有——`data::leaves_second_space_closed`/`should_skip_second_space`、
  单测真值表、`wipe.rs` 的 `locked()/app_data()/app_caches()` 跳过，均在此前的 B/C 移植里。
- **v0.5.46 明文 data 恢复出厂**：`wipe.rs` 的 formattable 判据已在。
- **v0.5.46 合并中不许走**：`report_merging`/`report_kernel_su_busy`/`report_magisk_busy` 三个提示方法一直在，
  但没有调用点；现在 `act.rs` 的 `refuses_to_leave` 把它们接到
  `Confirm::Reboot`/`Confirm::Wipe`/`Confirm::FactoryReset`/`Action::RebootTo` 四条路径：
  更新合并中、KernelSU/Magisk 正在写时，重启/给恢复出厂/擦除都会被拒绝并说明原因。
- 新增测试 `an_update_merging_holds_the_reboot_the_reset_and_the_wipe`。
- UI 471 项测试全过，clippy 全绿。

合并拦阻版镜像：`port/skyward-plq110-0.6.1-ossi-guards.img`，104,857,600 B，
sha256 `e6d658ccc96570f8581ce43f674c82529037c4dca3564543f9cad3d53d0a2fad`，ramdisk 89,892,736 B，
`recovery` sha256 `c9107747…`。

## 17series 全量对比（v0.2.49...v0.5.49）里再落两处通用修复

翻了 89 个提交的变更记录（docs/CHANGES.md），大多数是 17 系列机型特有或上游 0.6.x 已有的功能；
先落两处与机型无关、风险低的：

- **DNS 兜底（v0.5.17）**：网络给的 DNS 服务器一个都不答时，依次退到 `223.5.5.5 → 119.29.29.29 → 1.1.1.1`；
  但“网络根本没给服务器”仍按原来的错误报（`lookup(host, &[])` 不变）。
- **电池读数宽松化（v0.5.21）**：`charge_full` 等只用于显示的节点读不出来（负数、占位符）时当作没有该读数，
  不再让整条电池信息失败；只有 `capacity` 与 `status` 仍是必须的。

net 64 项、info 9 项、UI 471 项测试全过，clippy 全绿。

DNS/电池版镜像：`port/skyward-plq110-0.6.1-ossi-dns.img`，104,857,600 B，
sha256 `7cc66dbde3b34775fee8eb1d40f49cc2879c37935dd53ef7496321a282688889`，ramdisk 89,892,788 B，
`recovery` sha256 `c24c6380…`。

## 17series 再落两处（v0.5.20/22、v0.5.6）

- **/vendor 卸不掉（v0.5.20/22）**：`services::pin` 原来只锁配置里那几个服务；现在把**所有**可执行文件落在待写分区上的进程
  都锁进内存（Skyward 自己起的 wpa_supplicant、logd 也在内）；`running()` 在精确 exe 路径找不到时按**文件名**再找一次；
  `release_partitions` 对 busy 的挂载点本来就用 `umount_detach_over`（惰性卸载），这一半已在。
- **应用包名（v0.5.6）**：系统应用原来拿文件夹名当包名（MIUI 的 `Backup.apk` 真名是 `com.miui.backup`，`pm` 报 Unknown package）。
  现在从 APK 内的二进制 `AndroidManifest.xml` 解出 `<manifest package>`（字符串池 + 起始元素 + `package` 属性，UTF-8/UTF-16 都支持），
  解析失败才退回文件夹名。

UI 471 项测试全过，aarch64 clippy 全绿。

包名/挂载版镜像：`port/skyward-plq110-0.6.1-ossi-apps.img`，104,857,600 B，
sha256 `369a30f5615c775f7dc1d44a2041050db7713894fe4ce69b08cdc6b11578cc20`，ramdisk 89,894,596 B，
`recovery` sha256 `5ea8831d…`。

## 17series 的「已是最新也能重下」与其余两项核对

- **v0.5.18**：系统更新页在“已是最新版本”时，下载那一行改用“下载并更新”（`skyward_update::DOWNLOAD_AND_UPDATE`），
  可把当前版本的同一个包重新下一遍再刷进 recovery；原来这行也在，只是写着“下载”。
- **v0.5.19 壁纸文件夹**：核对本树，壁纸目录没有任何 `create_dir_all`，打字不会逐字建目录——这一项本树不存在该问题。
- **v0.5.19 二维码**：本树没有下载页二维码（那是 17series 自己加的网络下载页），无从移植。
- **v0.5.x UI 项**（前景滑杆、壁纸文件夹页、磁贴编辑）：上游 0.6.1 已有各自的换壁纸/磁贴界面；要按 17series 的具体页面搬，需要点名哪一个。

UI 471 项测试全过。

重下版镜像：`port/skyward-plq110-0.6.1-ossi-latest.img`，104,857,600 B，
sha256 `c1a450e11d46cb08fae2b117114943029d346965d3bc41f2cec60d7a23198b4b`，ramdisk 89,894,570 B，
`recovery` sha256 `f7244d97…`。
## 控制中心下拉时先去暗

- 现象：屏幕被空闲调暗（curtain 的 DARKEN 淡入）后马上下拉控制中心，面板会跟着暗一下，
  再按 BRIGHTEN（520 ms）慢慢亮起来，状态栏电量图标尤其明显。
- 修复：`Fade::snap`（无动画置位）；`control_pull` 一收到下拉就把 curtain 直接置 0，
  下拉的面板从第一帧就是亮的，不再透出之前的暗层。
- UI 471 项测试全过，clippy 全绿。

面板版镜像：`port/skyward-plq110-0.6.0-ossi-20261213-panel.img`，104,857,600 B，
sha256 `919001878a648dd51c679fd6a815d2a4bc29182b49f5dc3ee3c552df86266abd`，ramdisk 89,885,697 B，
`system/bin/recovery` sha256 `d4a96533…`。

## 控制中心按 480dpi 排版

- 设备配置（PLQ110）是 560dpi；控制中心的圆圈/卡片/字号是按 480dpi 的设计做的，560 下偏大。
- `compose_control_panel` 单独为控制页建一个 480dpi 的主题（`Theme::{light,dark}(w, h, 3.0)`，沿用当前明暗与强调色），
  页面下方的底图仍用设备主题；触摸命中随 480 的 Frame 走。
- 预览（`--device devices/PLQ110.toml`，560 设备）确认：`t4-control-light.png` 的圆圈、卡片、状态卡回到 480 的比例。
- UI 471 项测试全过，clippy 全绿。

控制中心 480 版镜像：`port/skyward-plq110-0.6.0-ossi-20261213-ctl480.img`，104,857,600 B，
sha256 `e0569fb68c29115b905c2b232918343262518980c2875b38462dcaf4d283bd6e`，ramdisk 89,886,537 B，
`system/bin/recovery` sha256 `025c648e…`。

## 玻璃基线的 480dpi 整机移植

- 0.5.32-glass 镜像的 `skyward/device.toml` 是 `density = 480`（1272 px / 424 dp）；
  现在的 PLQ110 配置是 560（363 dp），整套页面比玻璃设计大一号。
- 按玻璃基线把 `devices/PLQ110.toml` 改回 480，注释说明这是玻璃设计所用的密度；
  `skyward-config` 的断言同步改成 480。
- 控制中心原本已单独按 480 排版，现在整机都是 480，两者一致；预览 `preview-g480/02-home-light.png` 确认首页比例正常。
- skyward-config 33 项、UI 471 项测试全过，clippy 全绿。

玻璃 480 版镜像：`port/skyward-plq110-0.6.2-ossi-glass480.img`，104,857,600 B，
sha256 `8123c7ff39196674ed4df6dc3939cc0d312122e230c66bd862dc560b2814782f`，ramdisk 89,886,588 B，
`recovery` sha256 `025c648e…`（与 ctl480 同二进制，只有 device.toml 的密度/注释不同）。

## 任务页回到首页

- 玻璃基线里的任务页（`Screen::Tasks`）在 0.6.x 首页的 @tools 分组里没有入口，只能从“高级”页进。
- `home::Entry` 增加 `Tasks`（id `tasks`，名称 任务/任務/Tasks，时钟图标，打开 `Screen::Tasks`），
  默认放在 @tools 的第一行；首页排序页也能看到并移动它。
- 预览 `preview-tasks/02-home-light.png` 确认 @tools 第一行是“任务”。
- UI 471 项测试全过，clippy 全绿。

任务入口版镜像：`port/skyward-plq110-0.6.2-ossi-tasks.img`，104,857,600 B，
sha256 `586f4f918c6ed45c0730ad5e53d4fd132e6e32ae5b991d10fffa55be289fb32b`，ramdisk 89,886,643 B，
`recovery` sha256 `9d85f3c3…`。

## 熄灭前的调暗从 5% 提到 20%

日志（kernel.log 的 DSI backlight 记录）显示熄灭流程：满亮 → 365 ms 渐暗到 **5%** → 保持 7 s → 熄屏。
5% 时整屏几乎全黑，状态栏电量图标（半透明墨色）看着就是“变暗”，控制中心在这段时间下拉也是先暗后亮。

- `DIM_CEILING` 0.05 → 0.2：熄灭前的调暗最多到 20%，仍然能读出内容；`DIM_MS` 7 s 不变。
- 测试（含 `dim_level` 的断言）全过，clippy 全绿。

20% 调暗版镜像：`port/skyward-plq110-0.6.2-ossi-dim20.img`，104,857,600 B，
sha256 `5705d008643e5f7fb9602712f2cc14303e7e4ef540a0407f89b2a3ac8834452d`，ramdisk 89,886,644 B，
`recovery` sha256 `e65e4b4d…`。

## 启动时等 misc 设备就绪

新日志显示一次启动里 recovery 起了两次：3.2 s 第一次读 `/dev/block/by-name/misc` 失败退出
（`recovery failed: read ... misc: No such file or directory`），init 8.1 s 才重启成功——中间约 5 s 黑屏。

- 原因：by-name 链接随块设备就绪才建立，可能晚于 init 启动 recovery 服务。
- 修复：`recovery()` 读 BCB 前最多等 10 s（每 50 ms 重试），设备就绪就继续，不再让 init 重启整个进程。
- clippy 全绿。

启动等待版镜像：`port/skyward-plq110-0.6.2-ossi-bootwait.img`，104,857,600 B，
sha256 `fd18fc8e691cbd247b27ce7a2a21f4d6cf484ba85593858fb716dba4f90e638d`，ramdisk 89,886,736 B，
`recovery` sha256 `7601013d…`。

另外 AVI 是录屏功能的产物（1180 帧、65 MB、636×1400 MJPG），中间的黑段是录屏期间屏幕熄灭/锁屏，
录制的就是黑面板，属正常；`record: started/stopped` 与截图保存的日志都正常。

## 控制中心在锁屏上下拉时的黑屏

录屏 `11244.avi` 的黑段不是熄屏：控制中心在**锁屏**上下拉时，整页变黑（只有控制中心自己的
时钟/日期和第一行圆钮可见），收起后锁屏壁纸才重新出现。

- 原因：控制中心把“下面的页面”按可视带（Band）渲染并贴回；锁屏的壁纸是整张画出来的，
  带渲染下没有画出来，于是露出黑底。
- 修复：`compose_control_panel` 对 `Screen::Lock` 用**整页渲染**（band 为 None），其余页面仍用带渲染；
  `blit_band` 取屏幕高的一条，锁屏无滚动，正好整屏。
- UI 471 项测试全过，clippy 全绿。

控制中心黑屏版镜像：`port/skyward-plq110-0.6.2-ossi-ctlblack.img`，104,857,600 B，
sha256 `df6d28cfbbfd42f660f9eae9ad821ec136375260e303c629e39d5d3175384cc5`，ramdisk 89,886,682 B，
`recovery` sha256 `553a2f9b…`。

## 控制中心下面的页面改成整页渲染（所有页面）

上一版只把锁屏改成整页；截图显示控制中心在**首页**上下拉后上拉（关闭）会黑屏，
而 kernel.log 里 backlight 一直是 1055（面板没熄），是软件画面黑，不是熄屏。

- `compose_control_panel` 的“下面的页面”不再按 Band 渲染（首页/锁屏都一样整页渲染再取整屏），
  避免带渲染下壁纸不画、露出黑底；关闭时下面显示的就是完整的首页/锁屏。
- UI 471 项测试全过，clippy 全绿。

控制中心整页版镜像：`port/skyward-plq110-0.6.2-ossi-ctlunder.img`，104,857,600 B，
sha256 `e0e565290805cc4ca773ee6435c2088898bd69366babfbab096a8dc3bfcd18b9`，ramdisk 89,886,720 B，
`recovery` sha256 `80a949a3…`。

## 控制中心下拉/上拉黑屏的真正原因：curtain 被 snap 反了

前面为了修“下拉先暗后亮”，在 `control_pull` 里写了 `self.curtain.snap(false)`。
但 curtain 的 level 是**保留亮度**（1 = 亮，0 = 全黑，`Canvas::dim` 用 level 当 keep 乘），
`snap(false)` 等于每次下拉都把整屏乘成 0 —— 于是下拉变暗、上拉关闭后**完全黑**，背光却仍是 1055。

- 修复：`control_pull` 改成 `self.curtain.snap(true)`（立刻回到亮），下拉的面板本来就该是亮的；
- 新增测试：面板放走后再次 `compose`，断言画面上有亮像素（回归测试，能复现旧的 0 亮像素黑屏）；
- 下面是锁屏的整页渲染、其它页面保留带渲染与滚动；UI 471 项测试全过，clippy 全绿。

控制中心黑屏修复镜像：`port/skyward-plq110-0.6.2-ossi-curtain.img`，104,857,600 B，
sha256 `43af83b427a13274d17ebe1ff7c6501e8aeed015cfe54d2752b6ab1d3b964654`，ramdisk 89,886,676 B，
`recovery` sha256 `c920d9de…`。

## 控制中心拖开时背景黑：下面的页面又改回整页渲染

“下拉过程中背景黑、放手后才透明”是下面的页面在**拖动期间**按带渲染，壁纸（整张图）没画出来，
露出黑底；放手后重画一次才正常。控制中心本来就是从顶部拉起、页面通常在顶部，所以直接整页渲染：

- `compose_control_panel` 把 under 页面一律 `band: None` 整页渲染，再 `blit_band` 取整屏；
- 新增测试 `the_page_under_shows_while_the_panel_is_still_dragged_open`：顶边拖开面板（手指未松）时，
  面板下方那一行必须与首页原来的那一行一致；UI 现在 472 项全过，clippy 全绿。

拖动整页版镜像：`port/skyward-plq110-0.6.2-ossi-under2.img`，104,857,600 B，
sha256 `256445a2dc13e7c8872183672bee1497d621cbf1db13067eca91a5635f2983ff`，ramdisk 89,886,700 B，
`recovery` sha256 `9dcc75b6…`。

## 控制中心面板改成玻璃（半透明）

- `CONTROL_SHEET` 从 `rgb(0x12,0x12,0x17)` 改成带 alpha `0xdd`（87% 不透明）：面板不再是不透明黑卡，
  下面的页面/壁纸会透上来一点，拖动和放手后都是玻璃感；圆钮/卡片/状态卡仍保持原来的深色以便读字。
- 预览 `preview-glass/t4-control-light.png` 可见面板透出首页的浅色；边缘测试放宽为“边缘不是黑”；
  UI 473 项测试全过，clippy 全绿。

玻璃面板版镜像：`port/skyward-plq110-0.6.2-ossi-glass.img`，104,857,600 B，
sha256 `940322ffb4cb637704c525d90d526751e094c38188cf9be227a698110cf1c3c8`，ramdisk 89,886,722 B，
`recovery` sha256 `50a33071…`。

## 控制中心玻璃：背后的页面加模糊

录屏里 87% 的半透明面板让下面页面的文字清晰地透上来，看着乱。现在：

- `Frame.sheet` 记下面板的圆角矩形（`pages::control` 填）；
- `compose_control_panel` 在画半透明面板之前，把该矩形内的下面页面做一次盒式模糊（半径 10 dp），
  再叠 87% 的面板：下面的页面变成磨砂玻璃的底色，字不再可读；
- 拖动/关闭时矩形跟着面板的 `shift` 走；UI 473 项测试全过，clippy 全绿。

磨砂玻璃版镜像：`port/skyward-plq110-0.6.2-ossi-frost.img`，104,857,600 B，
sha256 `b981585c22a253bcd4aab571800dea89f4fa8a3be6ddc3e394cb4fec6307e42e`，ramdisk 89,889,060 B，
`recovery` sha256 `9b90b1bc…`。

## 磨砂区域裁成面板的圆角，不再露出矩形边

- 上一版模糊按面板的**外接矩形**写回，四角在圆角之外会露出一块磨砂的矩形，截图里红线标的就是这些边。
- `blur_rect` 增加圆角参数：只写圆角矩形内的像素，四角之外保持原页面；调用传 `m.card_radius`。
- UI 473 项测试全过，clippy 全绿。

圆角磨砂版镜像：`port/skyward-plq110-0.6.2-ossi-frost2.img`，104,857,600 B，
sha256 `83e7f2966afcde5fa5908399d00ca8dd9a5e374db03f8edc061c7e83ed1becf1`，ramdisk 89,889,524 B，
`recovery` sha256 `c8174ece…`。

## 更磨砂 + 面板外阴影收窄

- 玻璃磨砂：模糊半径 10dp → **18dp**，面板 alpha 0xdd → **0xe8**，透上来的字基本不可读；
- 面板外那圈黑：是面板的投影（26dp 扩散、alpha 46），缩小为 **14dp、alpha 22**，不再像一块黑把面板外面盖住。
- UI 473 项测试全过，clippy 全绿。

强磨砂版镜像：`port/skyward-plq110-0.6.2-ossi-frost3.img`，104,857,600 B，
sha256 `8da6186ef384802c04cd35d43707a503763b2cf83c647b6416e78079fac7cbd7`，ramdisk 89,889,524 B，
`recovery` sha256 `755c6181…`。

## 磨砂改成“一次算好，每帧只贴”

- 之前每帧都在 `blur_rect` 里做 18dp（54px）盒式模糊，一次约 4 亿次乘加，下拉拖动的每一帧都卡住；
  录屏里“面板外面一黑一黑”就是 UI 卡顿/录制线程拿不到新帧。
- 现在下面的页面只模糊**一次**（`blur_canvas`，滑窗盒式 O(w·h)），存进 `control_under_blurred`；
  每帧只按面板圆角矩形从模糊图拷贝一层（`frost_rect`），拖动时随 `shift` 移动。
- UI 473 项测试全过，clippy 全绿。

顺畅磨砂版镜像：`port/skyward-plq110-0.6.2-ossi-frost4.img`，104,857,600 B，
sha256 `7f4b8025fffe3cbdeb6d599f848d318864f3daaf1043ec31b1135073253f3113`，ramdisk 89,890,671 B，
`recovery` sha256 `59eba9cd…`。

## 控制中心拖动时的回归测试

- 新增 `the_page_shows_above_the_panel_while_it_is_dragged_up`：面板被向上拖走（`control_away > 0`）时，
  面板**上面**那一行、以及面板自己顶部留白处，必须和录屏页原样一致（不是黑）；
- 测试分别用首页和录屏页做下面页面，均通过：在当前合成逻辑里，拖动中面板外面/顶部留白都画的是下页。
- UI 474 项测试全过，clippy 全绿。

## 下拉打开时面板外面黑：底页的底色没画

- 参考视频（11232.mp4，实拍）里下拉打开时面板外面是首页；现在黑，是因为控制中心的“下面页面”只做了
  `pages::render`，首页那种由 compose 画背景场（hero 光晕/底色）的页面，画布本身是透明的，
  贴到黑底上就是黑的。
- 修复：建 under 画布时先用该页的 `frame.bg` 铺满，再把页面画上去；面板外面/顶部留白就有页面底色了。
- UI 474 项测试全过，clippy 全绿。

底页底色版镜像：`port/skyward-plq110-0.6.2-ossi-underbg.img`，104,857,600 B，
sha256 `325a92e2c2d6324e6415fe396f17debb15d679c0547078425e1eac6fc89a8143`，ramdisk 89,890,591 B，
`recovery` sha256 `366b3869…`。

## 首页回到玻璃基线的淡紫底（以 0.5.32-glass 为准）

- 从 0.5.32-glass 的首页取样：底色约 `#cdc6da`（淡紫灰），白卡片压在上面；当前 0.6.2 首页是灰白 `#f3f3f3`。
- `pages::home` 用 `HOME_FIELD = rgb(0xcd,0xc6,0xda)` 作首页底色（暗色主题与分屏侧栏仍用主题底色），
  `Frame.bg` 也设成该色：控制中心下拉时面板外面的底页、滚动边缘都是这层淡紫。
- 预览 `preview-field3/02-home-light.png` 确认首页是淡紫底 + 白卡片。
- 分屏两个测试按“侧栏保持主题底色”通过；UI 474 项全过，clippy 全绿。

玻璃首页版镜像：`port/skyward-plq110-0.6.2-ossi-field.img`，104,857,600 B，
sha256 `9af344240d1ce73cc3c54b15c565520776f232fd3cedcbd7e80d83bb70175d78`，ramdisk 89,890,575 B，
`recovery` sha256 `b1c9adc6…`。
