# 397 · Myth-Hades 203 换装 0.0.41 loader（GNOME 现役壳交付）

日期：2026-12-13 21:59–22:05（CST）

> **后续状态（2026-12-15）**：本文件是 12-13 当时的证据快照。天玑 9500S / Mali-G925 / v13 后续已由用户实机确认可正常进入 GNOME 并使用；下文“没有任何数据”只描述 12-13 当时的记录状态。
对象：LinuxHub `com.linuxhub.myth` versionCode 203（`Myth-Hades`），设备 RMX3357 / MT6893 / Android 13（`UKHMMB8PYTGECMNV`）

## 1 · 为什么要做

`openat2` 模拟与挂载表按戳刷新是 0.0.41 的主线修复（§94、§117），但 203 之前的壳里带的是
`5818d8c1…`（1,398,272 B，`openat2` 字符串 1 次），**这两条在现役 GNOME 壳上一直没交付**，
只算源码态验收（`docs/RESULTS.md` §0.4）。本轮把 `91711f0b…` 放进 APK 资产并覆盖安装。

## 2 · FACT

| 项 | 值 | 怎么来的 |
|---|---|---|
| 构建产物 | `app-release.apk` 1,956,645,164 B，sha256 `41ca7dec…4c83fab` | `./gradlew :app:assembleRelease` |
| 包内 loader | `assets/husk/arm64-v8a/libld.so` = **`91711f0b…`**，1,398,272 B | `unzip -p … \| shasum -a256` |
| 包内 libc | `49a8d415…`（**未换**） | 同上 |
| 包内新驱动资产 | `mali-vk-newgen/` 4 个条目 | `unzip -l \| grep -c` |
| 设备安装 | `Success`，22:00:59，versionCode 203 | `adb install -r` |
| 设备 `base.apk` | `41ca7dec…`（与桌面文件同值） | `adb shell sha256sum /data/app/…/base.apk` |
| 启动自愈 | `ensureInstalled refresh=false tree=49a8d415 want=49a8d415`，随后 `gpu-env family=mali-kbase` | `logcat` 22:01:26 |
| 桌面起来 | `gnome-shell` pid 25872、`gsd-xsettings` 26055、`SurfaceView[…MainActivity]` 在 SurfaceFlinger，22:05 截图可见完整 GNOME 桌面 | `ps`、`dumpsys SurfaceFlinger --list`、截图 |

`libld.so` 换了但 libc 没换，是因为 `ensureInstalled` 对两者用不同门槛：loader 比
`LOADER_SHA256`，libc 比 `LIBC_PATCHED_SHA256`。libc 这一版故意不动（`a09bae8a…` 与
`49a8d415…` 功能等同，差的只是 `openat2` 这个 2.39 不导出的空槽），回归时少一个变量。

## 3 · INFERENCE（未直接读到）

容器树里的 `files/linux/husk/libld.so` 无法直接读（release 包 `debuggable=false`，`run-as` 拒绝）。
判据是 `ensureInstalled` 里那条 `check(installed == LOADER_SHA256)`：不相等会抛异常并终止启动，
而应用启动、会话起来、桌面出画全部正常 —— 所以树里那份已经是 `91711f0b…`。

## 4 · UNVERIFIED

- tar 嵌套解包 139 的**复测**没在本轮跑（要用户手动，或等下一轮 device test）。
- 天玑 9500S（arch v13）用这份 loader + 新驱动能否起桌面：**2026-12-13 当时无数据；2026-12-15 已由用户实机确认可正常进入 GNOME，详见 `STATUS.md`。**
- 16 KiB / 64 KiB 页真机：仍未验证。

## 5 · 结论

「0.0.41 的 loader 只在发行包里、不在壳里」这条**已经作废**：`Myth-Hades` 203（12-13 夜版）
与 `husk-arm64.tar.gz` 里的 `libld.so` 是同一份 `91711f0b…`。KDE 灰度壳（`verse` 203）
仍走自己的 `f029a47b…`，两条线不同源是设计如此。
