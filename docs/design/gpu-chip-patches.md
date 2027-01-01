# GPU 按芯片补丁（单一入口）

> 目的：**每颗芯片要单独打的补丁，只能走这一张表**。不要再出现散落的
> `if (model == ...)`，也**不要**把芯片补丁写进 `etc/husk/gpu-env.extra`——
> 那个文件对所有设备生效，会让无关机型吃补丁（见 H67 的门禁）。

## 1 两个实现、同一张表

| 位置 | 角色 |
|---|---|
| `runtime/crates/gpu-env/src/lib.rs` → `CHIP_PATCHES` | 标准运行时（dist / 非 App 安装路径） |
| App `HuskRuntime.kt` → `chipPatchLines()` | 设备上实际写 `etc/husk/gpu-env` 的那一份 |

两张表必须逐条一致；新增芯片时**两边同时加**，并补单测（Rust 侧已有
`chip_patches_match_only_the_affected_models` / `a825_build_persists_chip_patch_into_guest_env` /
`a740_android15_build_persists_chip_patch_into_guest_env`）。

## 2 型号与 Android 版本从哪来

App 侧读 Android 的 `/sys/class/kgsl/kgsl-3d0/gpu_model`（真机形如 `Adreno825`、`Adreno740`），
写进 `etc/husk/gpu-model`；**guest/proot 里没有 `/sys`，所以不能在 guest 侧判定**。
Rust 侧读同一个文件（`read_gpu_model`），因此 guest 侧的会话/诊断也能用同一来源。

需要按 Android 版本限定的补丁，由 App 把 `Build.VERSION.SDK_INT` 写进
`etc/husk/android-sdk`，Rust 侧用 `read_android_sdk` 读取并对照 `ChipPatch::min_sdk`
（`0` = 不限制，`35` = Android 15 及以上）。文件缺失或非法时按“不满足”处理，
宁可不打补丁也不误伤。

归一化：`Adreno825` / `Adreno (TM) 825` / `adreno-825` → `adreno825`；
`Adreno740` / `Adreno (TM) 740` / `adreno-740` → `adreno740`
（小写 + 只留字母数字 + 去掉 `tm`）。

## 3 行的语义

- `!K=V`：**覆盖**既有值（写进 `etc/husk/gpu-env` 生效，loader 认这个前缀）
- `K=V`：缺失才补
- 传给 `execve` 的环境里去掉了 `!` / `-` 前缀
- 顺序：`family 默认行` → `芯片补丁` → `gpu-env.extra`（人工 A/B 仍可覆盖）

## 4 现有条目

| 型号 | 条件 | 补丁 | 原因 |
|---|---|---|---|
| `adreno825` | 无 | `!TU_DEBUG=sysmem` | **H67**：825 的 gmem/sysmem 参数上游与 `whitebelyash/mesa-tu8` 均未实机验证；横屏 2362×1080 下最左 ~65px 出现整屏高半透明脏柱 + 圆角黑块，挡住 dock。关 GMEM 平铺即消失（evidence 376）。代价：失去 GMEM 加速，**故仅 825** |
| `adreno740` | `min_sdk = 35`（Android 15+） | `!FD_DEV_FEATURES=enable_tp_ubwc_flag_hint=1` | **骁龙 8 Gen 2（Adreno 740）**：`TPL1_DBG_ECO_CNTL1.TP_UBWC_FLAG_HINT` 必须在设备上的每个 Vulkan 驱动间一致（Mesa `freedreno_dev_info.h`）。Mesa 对 a740 默认关闭该 hint 以对齐旧 v6xx 系统驱动；Android 15+ 的新固件系统驱动会打开它，Turnip 与系统驱动不一致时，系统小窗/状态栏等由 Android 合成器参与 GPU 合成的场景会闪屏/花屏。用 `FD_DEV_FEATURES` 打开 hint 与系统驱动对齐（上游 One UI / HyperOS 固件同款规避；GameSir/盖世游戏同一环境变量）。 |

`Adreno (TM) 830`（lfdevs 正式支持）、其他 `adreno7xx`/Mali 等型号**不得**命中
`adreno740` 补丁——已有单测守住。注意：这个 hint 仅在系统驱动本身打开它时才是对的；
如果某台 Android 15+ 的 740 固件实际仍用旧驱动（hint 关闭），打开它反而会产生同样的
闪屏，届时用 `etc/husk/gpu-env.extra` 覆盖（`!FD_DEV_FEATURES=enable_tp_ubwc_flag_hint=0`）
或后续加系统驱动探测再细分。

## 5 加一颗新芯片的流程

1. 在该型号上取证（现象 + 变量对照实验，像 evidence 376 那样）；
2. 在账本里开缺陷号（H 系列）；
3. 往两张表的 `CHIP_PATCHES` / `chipPatchLines()` 各加一条，写清 `why`；
4. 补单测：命中 / 不命中，以及 `min_sdk` 边界（缺文件、低版本、达标版本）；
5. 真机验证 + evidence；
6. 如果补丁是性能敏感的（如 `sysmem`），必须写进发布门禁：**只对该型号生效**。

## 6 根治路线优先于运行期补丁

运行期补丁是止血。能改驱动的就改驱动（例如 825 应走
`mesa-tu8` 的 `disable_gmem=True` 或修正 gmem/sysmem 参数后重编 Turnip），
让**默认路径**就正确，届时把表里那条删掉。
