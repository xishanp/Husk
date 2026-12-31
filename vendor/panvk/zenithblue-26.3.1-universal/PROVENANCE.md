# ZenithBlue universal PanVK v26.3.1（Mali kbase / glibc guest）

这是 Husk 仓库归档的新一代 Mali kbase PanVK 快照，覆盖 Mesa `pan_arch()` v6–v14。
它不是发行版 Mesa 自带的 DRM/Panthor ICD；guest 进程直接打开 `/dev/mali0`，经 kbase
执行 Vulkan，GL 由 Zink 落到这份 PanVK 上。

## 固定标识

| 项 | 值 |
|---|---|
| 上游项目 | `zenithblue-oss/panvk-kbase-android` |
| 版本 | `panvk-kbase-v26.3.1`（build 122i） |
| 驱动身份 | Mesa 26.3.0-devel（git `795ca7ff3e`, p0175, 2026-10-31） |
| 资产 | `libvulkan_panfrost-glibc-aarch64.so` → 本地名 `libvulkan_panfrost_newgen.so` |
| 解压后 SHA-256 | `063bcf0cacd6605458f01530e7fc4f4de43cda7d7a995d9518e1a6e38f5d0db6` |
| 压缩包 SHA-256 | `d570f0e544609fad3587fafcc0b950d0ba60458d10c3fb221e3b614dd7e05b00` |
| ABI | Linux aarch64 / glibc；最高需要 `GLIBC_2.38` |
| 覆盖 | arch v6–v14（含 v10、v11、v13、v14） |
| WSI | `VK_KHR_xcb_surface` / `xlib_surface` / `wayland_surface` / `android_surface` |
| 型号表 | 含 `G925-Immortalis`，不再把 v13 固定误报成 `G725` |
| 许可 | Mesa / 上游 MIT；SPIRV-Tools Apache-2.0；Wayland/XCB 许可证随目录保存 |

## 随驱动一起钉死的运行库

上游 ICD 的 `DT_NEEDED` 不只是驱动本身。这个目录同时归档以下 ABI 兼容运行库，压缩前
SHA-256 如下：

| 文件 | SHA-256 |
|---|---|
| `libSPIRV-Tools.so` | `079f334481513a281b73d982e019a98bf33cf733748acc10babe7ecc5230216c` |
| `libwayland-client.so.0` | `71579a32aec5488db877ac97cef27b5e2abe5839c8aaba7747ea843d1bcdec11` |
| `libxcb-dri3.so.0` | `4570e7ca83e089c71372812b736b4af3a11dfe1921ed9e0226a2bc520dc953b9` |
| `libxcb-present.so.0` | `b0f5da60c75def9f56d66fbc471e6da0416679d3fb137774001c30d4f4b0c706` |

- `libSPIRV-Tools.so` 由 Ubuntu 24.04 arm64 `spirv-tools 2023.6~rc1-2` 的静态库重建为 shared object。
- Wayland/XCB 来自 Ubuntu 26.04 arm64：`libwayland-client0 1.24.0-2`、
  `libxcb-dri3-0` / `libxcb-present0 1.17.0-2ubuntu1`。
- Ubuntu 24.04 原有的 Wayland 1.22 / libxcb 1.15 虽然 SONAME 相同，但缺少
  `wl_display_create_queue_with_name`、`xcb_dri3_import_syncobj_checked` 等符号，
  不能替代这些随驱动资产。

## 与 LinuxHub App 的边界

- **Husk 仓库负责**：驱动/依赖/许可证/SHA-256、kbase 权威探针源码与预编译程序、兼容矩阵和证据。
- **LinuxHub App 负责**：安装资产、执行探针、按 `RAW_GPU_ID → pan_arch()` 选 ICD，并在会话脚本里
  写入 `VK_ICD_FILENAMES` / reason 日志。当前实现从 `Myth-Hades 203` 起已接线。
- 两份仓库使用同一个判据：**universal 新驱动默认；只有 kbase 权威 arch ≤9 才选择 FristOneRR 旧驱动。**
  探针缺失、内核 UAPI 不可读或 arch 无法确定时保留 universal，不静默回旧驱动。

## 当前实机口径（2026-12-28）

- 天玑 9500S（Mali-G925 / arch v13）：用户实机确认可正常进入 GNOME 并使用；PanProbe `41 pass / 0 fail`，
  `gpu_id 0xd8300015`。
- 天玑 8200（Mali-G610 / arch v10）、天玑 8300 系（Mali-G615 / arch v11）、V12 整档与 V13 整档均已由用户实机确认可用；天玑 9000S（Mali-G710 / v10）、天玑 9200（Mali-G715 / v11）与天玑 9500（Mali v14 / v14）已获短视频平台用户反馈确认跑通。
- 上述支持结论已由用户端到端实机验收确认；原始日志作为可选工程取证单独记录，不再作为当前阻塞项。
- 早期 9500S 旧构建记录已结案，已被当前 universal 新驱动路径取代，不属于当前故障。
- 当前尚未实测的是 v6/v7 Helio；9000S、9200、9500 的原始六台阶日志未归档，支持结论来自短视频平台用户反馈。
- 9400E 白横线 / 小窗 139 不再作为发布阻塞项；AFBC/WSI pitch 仅保留为历史诊断假设。不要在 Qualcomm / MediaTek 间恢复全局尺寸归一化。
