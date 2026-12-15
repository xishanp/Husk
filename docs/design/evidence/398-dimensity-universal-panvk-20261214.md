# 398 · 天玑 universal PanVK 资产与 8200 / 9500S 实机状态（2026-12-14）

> **后续状态（2026-12-15）**：本文件保留 2026-12-14 的原始证据。天玑 9500S / G925 / v13 已由用户实机确认进入 GNOME 并使用；下面“是否全程走硬件 Zink/EGL、帧率与长跑日志”等条目是可选工程取证，不是当前功能故障。

## 范围

本证据把 Husk 仓库与 LinuxHub App 的天玑适配口径对齐：

- Husk 仓归档 universal PanVK `panvk-kbase-v26.3.1`、依赖闭包、许可证与 SHA-256。
- Husk 仓归档 kbase 权威探针源码和预编译 ELF。
- LinuxHub App 负责安装这些资产，并在会话启动时按 `RAW_GPU_ID → pan_arch()` 选择 ICD。
- 不把宿主 App 的 Kotlin 选路代码复制进 Husk；运行时的职责是提供可验证资产和明确边界。

## FACT · 资产身份

```text
libvulkan_panfrost_newgen.so
  解压后 sha256 063bcf0cacd6605458f01530e7fc4f4de43cda7d7a995d9518e1a6e38f5d0db6
  压缩包 sha256 d570f0e544609fad3587fafcc0b950d0ba60458d10c3fb221e3b614dd7e05b00

libSPIRV-Tools.so
  sha256 079f334481513a281b73d982e019a98bf33cf733748acc10babe7ecc5230216c

libwayland-client.so.0
  sha256 71579a32aec5488db877ac97cef27b5e2abe5839c8aaba7747ea843d1bcdec11

libxcb-dri3.so.0
  sha256 4570e7ca83e089c71372812b736b4af3a11dfe1921ed9e0226a2bc520dc953b9

libxcb-present.so.0
  sha256 b0f5da60c75def9f56d66fbc471e6da0416679d3fb137774001c30d4f4b0c706

husk-gpu-probe
  sha256 0958212591e69982d76b0a2ad55ae05afb69f9b1383fb8f766dd4526dd4086c9
```

驱动来源：`zenithblue-oss/panvk-kbase-android`，tag `panvk-kbase-v26.3.1`。
驱动报告 Mesa 26.3.0-devel（git `795ca7ff3e`），覆盖 arch v6–v14，含 `G925-Immortalis`。

## FACT · RMX3357 回归

```text
status=ok arch=9 source=kbase authority=authoritative_arch
icd=husk_panvk_guest.json reason=kbase_oldgen
GNOME 成功进入桌面
```

这证明权威 `arch <= 9` 的旧驱动分支仍可用。

## USER_STATED · 新代天玑

- 天玑 9500S（Mali-G925 / arch v13）：用户实机确认“完美运行”。
  9500S 此前原始探针结果：`41 pass / 0 fail`、`kbase CSF uAPI 1.30`、
  `gpu_id 0xd8300015`、`arch v13`、`Mali-G725/G925`。
- 天玑 8200（Mali-G610 / arch v10）：用户实机确认“完美运行”。

这些是用户侧端到端反馈，不是本仓库采集的完整六台阶原始输出。

## 当时未归档 / 后续已确认

1. 9500S / 8200 是否全程走硬件 Zink/EGL、是否落到 llvmpipe：**端到端可用已由用户实机确认；具体后端原始日志未归档，属于可选工程取证。**
2. 桌面实际帧率、30 分钟负载稳定性：原始曲线未归档，不作为当前功能故障。
3. G710（天玑 9000S）仍报告进不去桌面，未取得原始日志。
4. G715 / 天玑 9200（v11）与 v14 没有完整桌面验收；天玑 8300 系（G615 / v11）已实机跑通。
5. 9400E 白横线和小窗 139 不再作为发布阻塞项；AFBC/WSI pitch 保留为历史诊断假设。

## 禁止回退的口径

- 不把 `deviceName` 当成权威 arch；内核 UAPI 不可用时只记 `fallback_name`。
- 不因候选 Vulkan 初始化失败就静默切回旧驱动；保留 universal 并记录明确 reason。
- 不把 Mali AFBC 对齐规则全局套给 Qualcomm。
- 不再恢复会同时改变 Qualcomm 与 MediaTek 客户区尺寸的全局 32/16 对齐。
