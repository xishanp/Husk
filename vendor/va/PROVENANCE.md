# VA（视频硬解）资产

随发行包与 App assets 一起走的四份文件。它们解决的是同一个问题：离线包里
没有 `gstreamer1.0-vaapi`，也没有 `vainfo`，而 husk 的 VA 驱动是本仓库自己的
产物 —— 不随包发，重新初始化就只剩软解。

## 固定标识

| 文件 | 来源 | SHA-256 |
|---|---|---|
| `husk_drv_video.so` | 本仓库 `runtime/crates/va-driver`（`cargo build --release -p husk-va-driver`，产物 `libhusk_va_driver.so` 按 libva 命名规则改名） | `5f4b0b673d1d328d981a786928963a0a5387a835ca71ff02fa76827ea4d1d82e` |
| `libva_node_shim.so` | 本仓库 `runtime/crates/va-node-shim` | `356941936418239a8b41bc5d54ef8b6b44e8f01cc14967aa0032abab83dc16f0` |
| `libgstvaapi.so` | Ubuntu 24.04 `gstreamer1.0-vaapi` 的插件（该包不在离线清单里，故随包发） | `1a62d20f205cbf02b6c5499639a0f22f9b04f42c0ea34b47607663df006cdbcb` |
| `vainfo` | Ubuntu 24.04 `vainfo`（同上，不在离线清单里） | `db14307a3723b8b1a86e173a649688cddd9ffc0035f241da1d9878b6198103b3` |

前两份与本仓库 `runtime/target/aarch64-unknown-linux-gnu/release/` 下的构建产物
逐字节相同，可直接复现：

```sh
cd runtime
# 必须带下面两个 --remap-path-prefix：不带的话 Rust 会把构建机的 $HOME/.rustup 路径
# 写进 panic 字符串，`make dist` 的 private-paths 审计会判 FAIL（2026-12-01 实测）。
RUSTFLAGS="-C linker=$NDK/bin/clang -C link-arg=--target=aarch64-linux-gnu \
           -C link-arg=--sysroot=/tmp/nr-toolchain/root \
           --remap-path-prefix=$HOME=/build/home \
           --remap-path-prefix=/tmp/nr-toolchain/root=/build/sysroot" \
cargo build --release --target aarch64-unknown-linux-gnu -p husk-va-driver -p va-node-shim
cp target/aarch64-unknown-linux-gnu/release/libhusk_va_driver.so <rootfs>/usr/lib/aarch64-linux-gnu/dri/husk_drv_video.so
cp target/aarch64-unknown-linux-gnu/release/libva_node_shim.so  <rootfs>/usr/lib/aarch64-linux-gnu/
```

libva 只认 `*_drv_video.so` 这个命名，所以驱动要改名；`LIBVA_DRIVER_NAME=husk`
选中它。

## 状态（2026-12-01）

**只入库，不切默认路线。** H62 是「资产进 dist 与 assets」，本条已完成；
H61（VA 解码链在 1080p / High profile）仍然 OPEN：

- `vainfo` 在设备上仍以 SIGSEGV 退出（打印完 `VA-API version 1.20.0` 之后崩）；
- 因此默认视频路径仍是 libav 软解（HuskWD evidence 383 / 384 已验证能播）。

等 H61 打通并做过真机对比，再决定要不要把 `gstreamer1.0-vaapi` 打开。
