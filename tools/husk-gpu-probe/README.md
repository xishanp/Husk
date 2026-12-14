# husk-gpu-probe

Mali kbase 的权威 GPU 架构探针。它先通过 `KBASE_IOCTL_GET_GPUPROPS` 读取
`RAW_GPU_ID`，再按 Mesa `pan_arch()` 的规则计算 arch。Vulkan `deviceName` 只在
内核 UAPI 不可用时作为 `authority=fallback_name` 的诊断，不参与选路。

## 判据

```text
status=ok arch=13 source=kbase authority=authoritative_arch
gpu_id=0xd8300015 ... model=Mali-G725/G925
```

- `authority=authoritative_arch` 只证明 arch，不证明 Vulkan/EGL/Mutter 可渲染。
- `arch >= 10`：保留 universal PanVK。
- `arch <= 9`：允许 LinuxHub App 选择已验证的 FristOneRR 旧驱动。
- 探针失败、`arch=-1`、`source=vk_name`：保留 universal，并记录明确原因。

## 构建

```sh
sh tools/husk-gpu-probe/build.sh
```

脚本先在 Linux arm64 容器里编译自测版并跑纯解析测试，再编译目标二进制，最后只写回：

```text
tools/husk-gpu-probe/husk-gpu-probe
```

预编译程序 SHA-256：

```text
0958212591e69982d76b0a2ad55ae05afb69f9b1383fb8f766dd4526dd4086c9
```

## 运行

```sh
husk-gpu-probe
husk-gpu-probe --vk /path/to/libvulkan_panfrost_newgen.so
```

探针不提交 GPU job，不修改用户文件，只打开一个新的 `/dev/mali0` fd 完成版本/flag
握手并读取 GPU properties。
