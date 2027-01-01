//! GPU defaults shared by the Android App and the loader.
//!
//! The App calls this before starting the initial guest shell. A successful
//! hardware build also writes `/etc/husk/gpu-env`, which the loader reads for
//! nested exec and `env -i`. Keeping both paths in one crate prevents the App
//! and loader from disagreeing about the selected GPU family or driver.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

const PANVK_CANONICAL_ICD: &str = "/usr/share/vulkan/icd.d/husk_panvk_guest.json";
const PANVK_DRIVERS: &[&str] = &[
    "usr/lib/aarch64-linux-gnu/libvulkan_panfrost_husk.so",
    "usr/lib/aarch64-linux-gnu/libvulkan_panfrost_frist370_execva.so",
    "usr/lib/aarch64-linux-gnu/libvulkan_panfrost_frist370.so",
    "usr/lib/aarch64-linux-gnu/libvulkan_panfrost_x11.so",
    "usr/lib/aarch64-linux-gnu/libvulkan_panfrost_g77.so",
    "usr/lib/aarch64-linux-gnu/libvulkan_panfrost.so",
];
const PANVK_SOURCE_ICDS: &[&str] = &[
    "usr/share/vulkan/icd.d/husk_panvk_frist370_execva.json",
    "usr/share/vulkan/icd.d/husk_panvk_frist370.json",
    "usr/share/vulkan/icd.d/husk_panvk_x11.json",
    "usr/share/vulkan/icd.d/husk_panvk_g77.json",
    "usr/share/vulkan/icd.d/husk_panvk.json",
    "usr/share/vulkan/icd.d/husk_panvk_guest.json",
];

const FREEDRENO_CANONICAL_ICD: &str = "/usr/share/vulkan/icd.d/husk_freedreno_guest.json";
const FREEDRENO_DRIVERS: &[&str] = &[
    "usr/lib/aarch64-linux-gnu/libvulkan_freedreno.so",
    "usr/lib/aarch64-linux-gnu/libvulkan_freedreno.so.1",
    "usr/lib/libvulkan_freedreno.so",
    "usr/lib/libvulkan_freedreno.so.1",
];
const FREEDRENO_SOURCE_ICDS: &[&str] = &[
    "usr/share/vulkan/icd.d/freedreno_icd.aarch64.json",
    "usr/share/vulkan/icd.d/freedreno_icd.json",
    "usr/share/vulkan/icd.d/turnip_icd.aarch64.json",
    "usr/share/vulkan/icd.d/turnip_icd.json",
];
const FREEDRENO_NATIVE_DRI: &[&str] = &[
    "usr/lib/aarch64-linux-gnu/dri/kgsl_dri.so",
    "usr/lib/aarch64-linux-gnu/dri/freedreno_dri.so",
    "usr/lib/dri/kgsl_dri.so",
    "usr/lib/dri/freedreno_dri.so",
];

// PanVK 的 kbase 构建默认打开 DXVK 兼容特性，其中包含 geometryShader。
// zink 会为传统 GL 的四边形生成一个内部 GS；当前 Bifrost 后端在这条 NIR
// 路径上会 SIGSEGV。默认关闭兼容特性，DXVK 用户仍可在 guest 内显式导出
// PANVK_DXVK_COMPAT=1 覆盖这个填空值。
const PANVK_DXVK_COMPAT_DEFAULT: &str = "PANVK_DXVK_COMPAT=0";

static NEXT_FILE_TMP: AtomicU64 = AtomicU64::new(1);

fn json_string_field<'a>(text: &'a str, field: &str) -> Option<&'a str> {
    let key = format!("\"{field}\"");
    let key_at = text.find(&key)?;
    let after_key = &text[key_at + key.len()..];
    let colon = after_key.find(':')?;
    let after_colon = &after_key[colon + 1..];
    let start = after_colon.find('"')? + 1;
    let value = &after_colon[start..];
    let end = value.find('"')?;
    Some(&value[..end])
}

fn icd_api_version(rootfs: &Path, sources: &[&str]) -> String {
    for rel in sources {
        let Ok(text) = std::fs::read_to_string(rootfs.join(rel)) else {
            continue;
        };
        if let Some(version) = json_string_field(&text, "api_version") {
            if !version.is_empty() && version.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
                return version.to_string();
            }
        }
    }
    "1.0.0".to_string()
}

fn atomic_write(path: &Path, contents: &str) -> bool {
    let Some(parent) = path.parent() else {
        return false;
    };
    if std::fs::create_dir_all(parent).is_err() {
        return false;
    }
    let nonce = NEXT_FILE_TMP.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_extension(format!("tmp.{}.{nonce}", std::process::id()));
    if std::fs::write(&tmp, contents).is_err() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o644));
    }
    if std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return false;
    }
    true
}

fn ensure_icd(
    rootfs: &Path,
    canonical: &'static str,
    drivers: &[&str],
    sources: &[&str],
) -> Option<&'static str> {
    let driver = drivers.iter().find(|rel| rootfs.join(rel).is_file())?;
    let api_version = icd_api_version(rootfs, sources);
    let manifest = format!(
        "{{\n  \"ICD\": {{\n    \"api_version\": \"{api_version}\",\n    \"library_arch\": \"64\",\n    \"library_path\": \"/{driver}\"\n  }},\n  \"file_format_version\": \"1.0.1\"\n}}\n"
    );
    atomic_write(&rootfs.join(canonical.trim_start_matches('/')), &manifest).then_some(canonical)
}

fn env_name(line: &str) -> Option<&str> {
    let line = line.trim();
    let line = line
        .strip_prefix('!')
        .or_else(|| line.strip_prefix('-'))
        .unwrap_or(line);
    line.split_once('=').map(|(name, _)| name)
}

fn add_missing_defaults(existing: &str, required: &[&str]) -> String {
    let mut updated = existing.to_string();
    for required_line in required {
        let Some(required_name) = env_name(required_line) else {
            continue;
        };
        if updated
            .lines()
            .filter_map(env_name)
            .any(|name| name == required_name)
        {
            continue;
        }
        if !updated.ends_with('\n') {
            updated.push('\n');
        }
        updated.push_str(required_line);
        updated.push('\n');
    }
    updated
}

/// 单颗芯片的补丁（按 GPU 型号命中才追加）。
///
/// 这是**唯一**的芯片补丁入口，新增芯片只往 `CHIP_PATCHES` 里加一条即可：
/// 不要在各处散落 `if model == ...`，也不要写进共享的 `gpu-env.extra`
/// （那个文件对所有设备生效，会让无关机型吃补丁）。
pub struct ChipPatch {
    /// 归一化后的型号子串（小写、只剩字母数字、去掉 `tm`，如 `adreno825`）
    pub model: &'static str,
    /// 最低 Android SDK（API level，0 = 不限制）；由 App 写入 `etc/husk/android-sdk`
    pub min_sdk: u32,
    /// 追加到 `etc/husk/gpu-env` 的行；`!K=V` = 覆盖既有值，`K=V` = 缺失才补
    pub env: &'static [&'static str],
    /// 为什么、以及对应缺陷编号
    pub why: &'static str,
}

pub const CHIP_PATCHES: &[ChipPatch] = &[
    ChipPatch {
        model: "adreno825",
        min_sdk: 0,
        // H67：825 的 gmem/sysmem 参数上游与 mesa-tu8 都没在实机上验过，
        // 横屏 2362x1080 下最左 ~65px 会出现整屏高的半透明脏柱 + 圆角黑块，
        // 把 dock 整列挡住；关掉 GMEM 平铺（sysmem）后症状完全消失。
        // 代价是失去 GMEM 加速，所以**只能对 825 生效**。
        env: &["!TU_DEBUG=sysmem"],
        why: "H67 825 GMEM 参数未验证：横屏整列脏块挡住 dock（evidence 376）",
    },
    ChipPatch {
        model: "adreno740",
        min_sdk: 35,
        // 骁龙 8 Gen 2（Adreno 740）：Android 15+ 的新固件系统驱动设置了
        // TPL1_DBG_ECO_CNTL1.TP_UBWC_FLAG_HINT，而 Turnip 对 a740 默认关闭该 hint
        // （Mesa 为对齐旧 v6xx 系统驱动）。两边不一致时，系统小窗/状态栏等由
        // Android 合成器参与 GPU 合成的场景会闪屏。开启后与系统驱动对齐。
        env: &["!FD_DEV_FEATURES=enable_tp_ubwc_flag_hint=1"],
        why: "Adreno 740（8 Gen 2）+ Android 15+：TP_UBWC_FLAG_HINT 与系统驱动不一致会导致系统小窗/状态栏闪屏",
    },
];

/// App 在初始化时写入的 GPU 型号（Android 侧读 `kgsl-3d0/gpu_model`，guest 内看不到 /sys）
const GPU_MODEL_FILE: &str = "etc/husk/gpu-model";

/// App 在初始化时写入的 Android API level（`Build.VERSION.SDK_INT`），guest 里读不到 Build。
const ANDROID_SDK_FILE: &str = "etc/husk/android-sdk";

/// 读 `etc/husk/gpu-model`；缺文件或空行返回 `None`。
pub fn read_gpu_model(rootfs: &Path) -> Option<String> {
    std::fs::read_to_string(rootfs.join(GPU_MODEL_FILE))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// 读 `etc/husk/android-sdk`；缺文件或非法数字返回 `None`。
pub fn read_android_sdk(rootfs: &Path) -> Option<u32> {
    std::fs::read_to_string(rootfs.join(ANDROID_SDK_FILE))
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok())
}

/// 型号归一化：`Adreno825` / `Adreno (TM) 825` / `adreno-825` 都归到 `adreno825`。
pub fn normalize_gpu_model(model: &str) -> String {
    let mut out: String = model
        .to_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    out = out.replace("tm", "");
    out
}

/// 命中该型号且满足最低 Android SDK 的补丁；没有型号、没命中或 SDK 不满足返回 `None`。
pub fn chip_patch(model: &str, android_sdk: Option<u32>) -> Option<&'static ChipPatch> {
    let normalized = normalize_gpu_model(model);
    CHIP_PATCHES.iter().find(|p| {
        normalized.contains(p.model)
            && (p.min_sdk == 0 || android_sdk.is_some_and(|sdk| sdk >= p.min_sdk))
    })
}

/// 交给 `execve` 的环境行（去掉 `!` / `-` 前缀，那两个前缀只对 guest 环境文件有意义）。
fn exec_form(line: &str) -> String {
    let line = line.trim();
    line.strip_prefix('!')
        .or_else(|| line.strip_prefix('-'))
        .unwrap_or(line)
        .to_string()
}

fn write_guest_gpu_defaults(
    rootfs: &Path,
    family: &str,
    icd: &str,
    body: &str,
    required: &[&str],
    chip: &[&str],
) {
    let path = rootfs.join("etc/husk/gpu-env");
    let family_line = format!("@GPU_FAMILY={family}");
    if let Ok(existing) = std::fs::read_to_string(&path) {
        if existing.contains(&family_line) && existing.contains(icd) {
            let mut migrated = add_missing_defaults(&existing, required);
            migrated = add_missing_defaults(&migrated, chip);
            if migrated != existing {
                let _ = atomic_write(&path, &migrated);
            }
            return;
        }
    }
    let defaults = format!(
        "{family_line}\n\
__EGL_VENDOR_LIBRARY_FILENAMES=/usr/share/glvnd/egl_vendor.d/50_mesa.json\n\
{body}"
    );
    let defaults = add_missing_defaults(&defaults, chip);
    let _ = atomic_write(&path, &defaults);
}

fn ensure_mali_defaults(rootfs: &Path, icd: &str, chip: &[&str]) {
    write_guest_gpu_defaults(
        rootfs,
        "mali-kbase",
        icd,
        &format!(
            "\
VK_ICD_FILENAMES={icd}\n\
VK_DRIVER_FILES={icd}\n\
!MESA_LOADER_DRIVER_OVERRIDE=zink\n\
!GALLIUM_DRIVER=zink\n\
-LIBGL_ALWAYS_SOFTWARE\n\
MESA_GLES_VERSION_OVERRIDE=3.2\n\
{PANVK_DXVK_COMPAT_DEFAULT}\n\
GSK_RENDERER=cairo\n"
        ),
        &[PANVK_DXVK_COMPAT_DEFAULT],
        chip,
    );
}

fn ensure_adreno_defaults(rootfs: &Path, icd: &str, native_gl: bool, chip: &[&str]) {
    let gl_lines = if native_gl {
        "!MESA_LOADER_DRIVER_OVERRIDE=kgsl\n!GALLIUM_DRIVER=freedreno\n"
    } else {
        "!MESA_LOADER_DRIVER_OVERRIDE=zink\n!GALLIUM_DRIVER=zink\n"
    };
    write_guest_gpu_defaults(
        rootfs,
        "adreno-kgsl",
        icd,
        &format!(
            "\
VK_ICD_FILENAMES={icd}\n\
VK_DRIVER_FILES={icd}\n\
TURNIP_KMD=kgsl\n\
FD_FORCE_KGSL=1\n\
MESA_VK_WSI_PRESENT_MODE=mailbox\n\
vblank_mode=0\n\
-LIBGL_ALWAYS_SOFTWARE\n\
{gl_lines}"
        ),
        &[],
        chip,
    );
}

fn freedreno_native_gl(rootfs: &Path) -> bool {
    FREEDRENO_NATIVE_DRI
        .iter()
        .any(|rel| rootfs.join(rel).is_file())
}

/// Build the environment inherited by the initial guest shell and, for a
/// hardware path, persist the loader defaults used by later execs.
///
/// `software=true` is an explicit escape hatch. It emits `HUSK_GPU=llvmpipe`
/// as well as the Mesa variables so the loader does not re-apply a hardware
/// default from `/etc/husk/gpu-env` in a nested process.
pub fn build(
    rootfs: &Path,
    mali_available: bool,
    adreno_available: bool,
    software: bool,
) -> Vec<String> {
    let mut env = Vec::new();
    // 每芯片补丁：只有 `etc/husk/gpu-model` 命中某个 `ChipPatch` 才生效；
    // Android 15+ 条件由 App 写入的 `etc/husk/android-sdk` 判定。
    let chip: &[&str] = read_gpu_model(rootfs)
        .and_then(|m| chip_patch(&m, read_android_sdk(rootfs)))
        .map(|p| p.env)
        .unwrap_or(&[]);
    if software {
        env.push("HUSK_GPU=llvmpipe".to_string());
        env.push("LIBGL_ALWAYS_SOFTWARE=1".to_string());
        env.push("GALLIUM_DRIVER=llvmpipe".to_string());
        env.push("MESA_LOADER_DRIVER_OVERRIDE=swrast".to_string());
        let lvp = rootfs.join("usr/share/vulkan/icd.d/lvp_icd.json");
        if lvp.exists() {
            let lvp = lvp.display().to_string();
            env.push(format!("VK_ICD_FILENAMES={lvp}"));
            env.push(format!("VK_DRIVER_FILES={lvp}"));
        }
        return env;
    }

    let egl_vendor = rootfs.join("usr/share/glvnd/egl_vendor.d/50_mesa.json");
    if egl_vendor.exists() {
        env.push(format!(
            "__EGL_VENDOR_LIBRARY_FILENAMES={}",
            egl_vendor.display()
        ));
    }

    if mali_available {
        if let Some(icd) = ensure_icd(
            rootfs,
            PANVK_CANONICAL_ICD,
            PANVK_DRIVERS,
            PANVK_SOURCE_ICDS,
        ) {
            ensure_mali_defaults(rootfs, icd, chip);
            env.push(format!("VK_ICD_FILENAMES={icd}"));
            env.push(format!("VK_DRIVER_FILES={icd}"));
            env.push("MESA_LOADER_DRIVER_OVERRIDE=zink".to_string());
            env.push("GALLIUM_DRIVER=zink".to_string());
            env.push("MESA_GLES_VERSION_OVERRIDE=3.2".to_string());
            env.push(PANVK_DXVK_COMPAT_DEFAULT.to_string());
        }
    } else if adreno_available {
        if let Some(icd) = ensure_icd(
            rootfs,
            FREEDRENO_CANONICAL_ICD,
            FREEDRENO_DRIVERS,
            FREEDRENO_SOURCE_ICDS,
        ) {
            let native_gl = freedreno_native_gl(rootfs);
            ensure_adreno_defaults(rootfs, icd, native_gl, chip);
            env.push(format!("VK_ICD_FILENAMES={icd}"));
            env.push(format!("VK_DRIVER_FILES={icd}"));
            env.push("TURNIP_KMD=kgsl".to_string());
            env.push("FD_FORCE_KGSL=1".to_string());
            env.push("MESA_VK_WSI_PRESENT_MODE=mailbox".to_string());
            env.push("vblank_mode=0".to_string());
            if native_gl {
                env.push("MESA_LOADER_DRIVER_OVERRIDE=kgsl".to_string());
                env.push("GALLIUM_DRIVER=freedreno".to_string());
            } else {
                env.push("MESA_LOADER_DRIVER_OVERRIDE=zink".to_string());
                env.push("GALLIUM_DRIVER=zink".to_string());
            }
        }
    }

    for line in chip {
        env.push(exec_form(line));
    }

    env
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_dir(name: &str) -> std::path::PathBuf {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::current_dir()
            .unwrap()
            .join(format!("husk-{name}-{}-{nonce}", std::process::id()))
    }

    fn write(path: &Path, contents: &[u8]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, contents).unwrap();
    }

    #[test]
    fn mali_generates_guest_relative_icd_and_loader_defaults() {
        let root = test_dir("gpu-env");
        let egl = root.join("usr/share/glvnd/egl_vendor.d/50_mesa.json");
        let source_icd = root.join(PANVK_SOURCE_ICDS[0]);
        let driver = root.join(PANVK_DRIVERS[0]);
        write(&egl, b"{}");
        write(
            &source_icd,
            format!(
                "{{\"ICD\":{{\"api_version\":\"1.4.352\",\"library_path\":\"{}/usr/lib/aarch64-linux-gnu/libvulkan_panfrost_husk.so\"}}}}",
                root.display()
            )
            .as_bytes(),
        );
        write(&driver, b"driver");
        // An upgraded tree can still contain the old vendor-named driver. The
        // canonical ICD must select the managed snapshot first, not whatever
        // stale file happens to sort earlier on disk.
        write(&root.join(PANVK_DRIVERS[1]), b"stale-driver");

        let env = build(&root, true, false, false);
        assert!(env
            .iter()
            .any(|v| v == &format!("VK_ICD_FILENAMES={PANVK_CANONICAL_ICD}")));
        assert!(env.iter().any(|v| v == "MESA_LOADER_DRIVER_OVERRIDE=zink"));
        assert!(env.iter().any(|v| v == "GALLIUM_DRIVER=zink"));
        assert!(env.iter().any(|v| v == "MESA_GLES_VERSION_OVERRIDE=3.2"));
        assert!(env.iter().any(|v| v == PANVK_DXVK_COMPAT_DEFAULT));

        let canonical =
            std::fs::read_to_string(root.join(PANVK_CANONICAL_ICD.trim_start_matches('/')))
                .unwrap();
        assert!(canonical.contains(
            "\"library_path\": \"/usr/lib/aarch64-linux-gnu/libvulkan_panfrost_husk.so\""
        ));
        assert!(canonical.contains("\"api_version\": \"1.4.352\""));
        assert!(!canonical.contains(&root.display().to_string()));
        assert!(!canonical.contains("/data/"));

        let defaults = std::fs::read_to_string(root.join("etc/husk/gpu-env")).unwrap();
        assert!(defaults.contains("@GPU_FAMILY=mali-kbase"));
        assert!(defaults.contains(&format!("VK_ICD_FILENAMES={PANVK_CANONICAL_ICD}")));
        assert!(defaults.contains("!MESA_LOADER_DRIVER_OVERRIDE=zink"));
        assert!(defaults.contains("-LIBGL_ALWAYS_SOFTWARE"));
        assert!(defaults.contains(PANVK_DXVK_COMPAT_DEFAULT));
        assert!(!defaults.contains("/data/"));

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn adreno_prefers_native_freedreno_then_falls_back_to_zink() {
        let root = test_dir("gpu-adreno");
        let egl = root.join("usr/share/glvnd/egl_vendor.d/50_mesa.json");
        let source_icd = root.join(FREEDRENO_SOURCE_ICDS[0]);
        let driver = root.join(FREEDRENO_DRIVERS[0]);
        let native_dri = root.join(FREEDRENO_NATIVE_DRI[0]);
        write(&egl, b"{}");
        write(
            &source_icd,
            b"{\"ICD\":{\"api_version\":\"1.4.352\",\"library_path\":\"/usr/lib/aarch64-linux-gnu/libvulkan_freedreno.so\"}}",
        );
        write(&driver, b"driver");
        write(&native_dri, b"dri");

        let env = build(&root, false, true, false);
        assert!(env
            .iter()
            .any(|v| v == &format!("VK_ICD_FILENAMES={FREEDRENO_CANONICAL_ICD}")));
        assert!(env.iter().any(|v| v == "TURNIP_KMD=kgsl"));
        assert!(env.iter().any(|v| v == "FD_FORCE_KGSL=1"));
        assert!(env.iter().any(|v| v == "MESA_LOADER_DRIVER_OVERRIDE=kgsl"));
        assert!(env.iter().any(|v| v == "GALLIUM_DRIVER=freedreno"));
        assert!(!env.iter().any(|v| v.starts_with("PANVK_DXVK_COMPAT=")));

        let canonical =
            std::fs::read_to_string(root.join(FREEDRENO_CANONICAL_ICD.trim_start_matches('/')))
                .unwrap();
        assert!(canonical
            .contains("\"library_path\": \"/usr/lib/aarch64-linux-gnu/libvulkan_freedreno.so\""));
        assert!(!canonical.contains(&root.display().to_string()));

        std::fs::remove_file(&native_dri).unwrap();
        std::fs::remove_file(root.join("etc/husk/gpu-env")).unwrap();
        let env = build(&root, false, true, false);
        assert!(env.iter().any(|v| v == "MESA_LOADER_DRIVER_OVERRIDE=zink"));
        assert!(env.iter().any(|v| v == "GALLIUM_DRIVER=zink"));

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn missing_driver_does_not_fake_hardware_or_write_defaults() {
        let root = test_dir("gpu-empty");
        std::fs::create_dir_all(&root).unwrap();
        assert!(build(&root, false, false, false).is_empty());
        assert!(build(&root, true, false, false).is_empty());
        assert!(build(&root, false, true, false).is_empty());
        assert!(!root.join("etc/husk/gpu-env").exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn software_override_is_forwarded_to_loader() {
        let root = test_dir("gpu-soft");
        std::fs::create_dir_all(&root).unwrap();
        let env = build(&root, true, false, true);
        assert!(env.iter().any(|v| v == "HUSK_GPU=llvmpipe"));
        assert!(env.iter().any(|v| v == "GALLIUM_DRIVER=llvmpipe"));
        assert!(env
            .iter()
            .any(|v| v == "MESA_LOADER_DRIVER_OVERRIDE=swrast"));
        assert!(!root.join("etc/husk/gpu-env").exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn preserves_existing_matching_loader_defaults() {
        let root = test_dir("gpu-custom");
        write(
            &root.join("usr/share/vulkan/icd.d/husk_panvk_frist370_execva.json"),
            b"{\"ICD\":{\"api_version\":\"1.4.352\"}}",
        );
        write(&root.join(PANVK_DRIVERS[0]), b"driver");
        write(
            &root.join("etc/husk/gpu-env"),
            format!("# custom\n@GPU_FAMILY=mali-kbase\nVK_ICD_FILENAMES={PANVK_CANONICAL_ICD}\n")
                .as_bytes(),
        );
        let _ = build(&root, true, false, false);
        let preserved = std::fs::read_to_string(root.join("etc/husk/gpu-env")).unwrap();
        assert!(preserved.starts_with("# custom\n"));
        assert!(preserved.contains(PANVK_DXVK_COMPAT_DEFAULT));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn preserves_explicit_panvk_dxvk_compatibility_override() {
        let root = test_dir("gpu-dxvk-custom");
        write(
            &root.join("usr/share/vulkan/icd.d/husk_panvk_frist370_execva.json"),
            b"{\"ICD\":{\"api_version\":\"1.4.352\"}}",
        );
        write(&root.join(PANVK_DRIVERS[0]), b"driver");
        write(
            &root.join("etc/husk/gpu-env"),
            format!(
                "@GPU_FAMILY=mali-kbase\nVK_ICD_FILENAMES={PANVK_CANONICAL_ICD}\nPANVK_DXVK_COMPAT=1\n"
            )
            .as_bytes(),
        );
        let _ = build(&root, true, false, false);
        let preserved = std::fs::read_to_string(root.join("etc/husk/gpu-env")).unwrap();
        assert!(preserved.contains("PANVK_DXVK_COMPAT=1\n"));
        assert!(!preserved.contains("PANVK_DXVK_COMPAT=0\n"));
        std::fs::remove_dir_all(&root).unwrap();
    }

    fn adreno_root(name: &str) -> std::path::PathBuf {
        let root = test_dir(name);
        write(
            &root.join("usr/share/glvnd/egl_vendor.d/50_mesa.json"),
            b"{}",
        );
        write(
            &root.join(FREEDRENO_SOURCE_ICDS[0]),
            b"{\"ICD\":{\"api_version\":\"1.4.352\",\"library_path\":\"/usr/lib/aarch64-linux-gnu/libvulkan_freedreno.so\"}}",
        );
        write(&root.join(FREEDRENO_DRIVERS[0]), b"driver");
        root
    }

    #[test]
    fn normalizes_gpu_model_spellings() {
        for raw in ["Adreno825", "Adreno (TM) 825", "adreno-825", "ADRENO825"] {
            assert_eq!(normalize_gpu_model(raw), "adreno825", "raw={raw}");
        }
        for raw in ["Adreno740", "Adreno (TM) 740", "adreno-740", "ADRENO740"] {
            assert_eq!(normalize_gpu_model(raw), "adreno740", "raw={raw}");
        }
    }

    #[test]
    fn chip_patches_match_only_the_affected_models() {
        assert!(chip_patch("Adreno825", None).is_some());
        assert!(chip_patch("Adreno (TM) 825", Some(34)).is_some());
        // 830 是 lfdevs 正式支持的型号，绝不能吃 825 的 sysmem 补丁
        assert!(chip_patch("Adreno (TM) 830", Some(36)).is_none());
        // Adreno 740（骁龙 8 Gen 2）只在 Android 15+ 命中
        assert!(chip_patch("Adreno 740", None).is_none());
        assert!(chip_patch("Adreno (TM) 740", Some(34)).is_none());
        let a740 = chip_patch("Adreno (TM) 740", Some(35)).expect("a740 on Android 15");
        assert_eq!(a740.model, "adreno740");
        assert!(a740
            .env
            .iter()
            .any(|line| line.contains("enable_tp_ubwc_flag_hint=1")));
        // 其他 Adreno 7xx / Mali 不吃 740 的补丁
        assert!(chip_patch("Adreno (TM) 750", Some(36)).is_none());
        assert!(chip_patch("Adreno 730", Some(36)).is_none());
        assert!(chip_patch("Mali-G715", Some(36)).is_none());
        assert!(chip_patch("", Some(36)).is_none());
    }

    #[test]
    fn a825_build_persists_chip_patch_into_guest_env() {
        let root = adreno_root("gpu-a825-chip-patch");
        write(&root.join(GPU_MODEL_FILE), b"Adreno825\n");

        let env = build(&root, false, true, false);
        // exec 形态不带 `!` 前缀
        assert!(env.iter().any(|v| v == "TU_DEBUG=sysmem"), "env={env:?}");

        let guest = std::fs::read_to_string(root.join("etc/husk/gpu-env")).unwrap();
        assert!(guest.contains("!TU_DEBUG=sysmem"), "guest={guest}");

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn other_adreno_models_do_not_get_the_a825_patch() {
        let root = adreno_root("gpu-a830-no-chip-patch");
        write(&root.join(GPU_MODEL_FILE), b"Adreno (TM) 830\n");
        write(&root.join(ANDROID_SDK_FILE), b"36\n");

        let env = build(&root, false, true, false);
        assert!(
            !env.iter().any(|v| v.starts_with("TU_DEBUG=")),
            "env={env:?}"
        );
        assert!(
            !env.iter().any(|v| v.starts_with("FD_DEV_FEATURES=")),
            "env={env:?}"
        );

        let guest = std::fs::read_to_string(root.join("etc/husk/gpu-env")).unwrap();
        assert!(!guest.contains("TU_DEBUG"), "guest={guest}");
        assert!(!guest.contains("FD_DEV_FEATURES"), "guest={guest}");

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a740_android15_build_persists_chip_patch_into_guest_env() {
        let root = adreno_root("gpu-a740-sdk35");
        write(&root.join(GPU_MODEL_FILE), b"Adreno740\n");
        write(&root.join(ANDROID_SDK_FILE), b"35\n");

        let env = build(&root, false, true, false);
        // exec 形态不带 `!` 前缀
        assert!(
            env.iter()
                .any(|v| v == "FD_DEV_FEATURES=enable_tp_ubwc_flag_hint=1"),
            "env={env:?}"
        );

        let guest = std::fs::read_to_string(root.join("etc/husk/gpu-env")).unwrap();
        assert!(
            guest.contains("!FD_DEV_FEATURES=enable_tp_ubwc_flag_hint=1"),
            "guest={guest}"
        );

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a740_android14_does_not_get_the_patch() {
        let root = adreno_root("gpu-a740-sdk34");
        write(&root.join(GPU_MODEL_FILE), b"Adreno740\n");
        write(&root.join(ANDROID_SDK_FILE), b"34\n");

        let env = build(&root, false, true, false);
        assert!(
            !env.iter().any(|v| v.starts_with("FD_DEV_FEATURES=")),
            "env={env:?}"
        );

        let guest = std::fs::read_to_string(root.join("etc/husk/gpu-env")).unwrap();
        assert!(!guest.contains("FD_DEV_FEATURES"), "guest={guest}");

        std::fs::remove_dir_all(&root).unwrap();
    }
}
