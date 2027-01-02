//! exec 层的「统一接口」：一次 exec 里该补的**参数**，只在这里补。
//!
//! ## 为什么环境变量之外还要一层
//!
//! `gpuenv` 管得住「变量」，管不住「命令行」。而有些程序的正确启动**必须**带特定
//! 参数：Firefox 少了 `-profile <dir>` 会按入口各建一个 profile，第二个入口就会
//! 撞上同一份配置上的锁，表现是「Firefox 已在运行但没有响应」的死窗口。
//!
//! 以前这条规则写在 `doro-firefox` / `firefox-bin` 的 sh 壳里。壳的问题是**可被
//! 绕过**：Firefox 自己点「设为默认浏览器」时会用
//! `g_app_info_create_from_commandline()` 生成 `userapp-Firefox-XXXX.desktop`，
//! 里面的 Exec 直指二进制，任何 sh 壳都被跳过。
//!
//! ## 覆盖面（写清楚，别再写成"没有入口能跳过"）
//!
//! - `execv` / `execvp` / `execvpe` / `posix_spawn` / `system` → 最终折到 `execve` 钩子：**覆盖**
//! - `execveat` → 本文件外的钩子把它折成一次 `execve`（含 dirfd 相对路径解析）：**覆盖**
//! - `execveat(AT_EMPTY_PATH)` / `fexecve` → 返回 `ENOSYS`，glibc 回退到
//!   `/proc/self/fd/N` 再走 `execve`：**靠回退覆盖**，本身不注入
//! - 直接 `syscall(SYS_execveat, …)`：**不覆盖**（内核层没有拦截点）
//!
//! ## 保底（fail-open —— 宁可少补，不可把应用弄起不来）
//!
//! 1. 任何一步拿不准（分配失败、目标不可读、规则判断所需文件缺失）→ **原样放行**，
//!    不注入，并写一条 `skip|…` 日志。
//! 2. 特征判断要求目标本身是 ELF（`\x7fELF`）。同目录有 `chrome-sandbox` 但目标
//!    是 shell 脚本时不再补 `--no-sandbox`——那会把脚本的 `$1` 变成 `--no-sandbox`。
//! 3. 注入前先查参数是否已存在：调用方给的永远优先，永不覆盖。
//! 4. `NR_EXEC_POLICY_OFF=1` 整层关掉（bisect 用）。
//!
//! ## 特征表（改规则只改这里 + 对应的 `*_like()`）
//!
//! | 特征 | 判定位置 | 动作 |
//! | --- | --- | --- |
//! | 同目录存在 `chrome-sandbox` **且目标为 ELF** | `chromium_like()` 规则 1 | 补 `--no-sandbox` |
//! | basename ∈ {chrome, chromium, electron, brave, msedge, …} | `chromium_like()` 规则 2 | 补 `--no-sandbox` |
//! | guest 路径 == `/opt/firefox/firefox-bin[.real]` **且非子进程** | `ensure_args()` | 补 `-profile /opt/firefox/doro-profile` |
//! | guest 路径 == `/opt/QQ/qq` | `chromium()` | 用 `--ozone-platform=x11`（QQ 快捷登录窗口在无 DRM render node 的 Wayland 下不映射） |
//! | basename ∈ {promecefpluginhost, QtWebEngineProcess} 或同目录有 `libcef.so`（非 Electron） | `cef_like()` | 补 `--no-sandbox`、`--disable-gpu-sandbox`、`--disable-dev-shm-usage` |
//! | 其余（含 Claude Code 这类单文件 ELF、纯 CLI） | — | **不注入**，只记日志 |
//!
//! 日志：`<rootfs>/tmp/nr-execpolicy.log`，一行一条
//! `execpolicy|<pid>|<inject\|skip\|off>|<family>|<arg>|<path>`。
//! `NR_EXEC_POLICY_LOG=off` 关掉。
//!
//! ## 规矩
//!
//! 1. **幂等**：参数已经存在就一个都不加。调用方自己给的 `-profile` 永远优先，
//!    所以「换个 profile 启动」这种用法不会被我们改掉。
//! 2. **目标必须真的存在**才注入（`-profile /opt/firefox/doro-profile` 只在那个
//!    目录确实在的时候加），否则指向不存在的目录会让 Firefox 起不来，比不加更糟。
//! 3. **认路径不认名字**：只有 guest 绝对路径命中才生效，`/tmp/evil/firefox-bin`
//!    这种不会蹭到策略。
//! 4. **可关**：`NR_EXEC_POLICY_OFF` 取真值（1/true/yes/on）时整层跳过，bisect 用。
//!
//! ## 内存
//!
//! 注入后的 argv 用 malloc 分配，由 [`ExecArgs`] 的 Drop 释放。execve 成功时进程
//! 映像被换掉，析构不会跑（也不需要跑）；只有失败返回才走到 Drop。所以不存在泄漏。

use crate::{CChar, CInt, PATH_MAX};

extern "C" {
    fn malloc(size: usize) -> *mut u8;
    fn free(ptr: *mut u8);
}

/// argv 最多看这么多项。execve 的合法参数远小于此；超出就原样放行，
/// 绝不因为「表太长」把调用方的参数截断。
const MAX_ARGS: usize = 4096;

/// Firefox 本体（真实 ELF）。Mozilla 自带的 `/opt/firefox/firefox` 是 sh 启动器，
/// 它最后 exec 的是这个路径。
const FIREFOX_BIN: &[u8] = b"/opt/firefox/firefox-bin";
/// 历史兼容：0.0.39 之前我们的壳把原 ELF 改名成这个。老容器可能还没迁移。
const FIREFOX_BIN_REAL: &[u8] = b"/opt/firefox/firefox-bin.real";
/// 统一 profile 的目录。
const FIREFOX_PROFILE: &[u8] = b"/opt/firefox/doro-profile";

/// Chromium 系每个发行版都在可执行文件旁边放一个 setuid 沙箱辅助程序。
/// 它是判断「这个二进制是不是 Chromium 系」最可靠的信号 —— 比名字可靠，
/// Electron 应用的可执行文件名五花八门（electron / 某 App 自己的名字）。
const CHROME_SANDBOX_NAME: &[u8] = b"chrome-sandbox";
/// Crashpad's helper is an ELF in the Chromium directory, but it does not parse
/// Chromium browser switches. Treating it as the browser caused a noisy
/// `unrecognized option '--no-sandbox'` on every Claude/VSCode launch.
const CHROME_CRASHPAD: &[u8] = b"chrome_crashpad_handler";
/// 名字兜底：发行版自带的 Chromium/Chrome 不一定被我们扫到沙箱文件
/// （比如包管理器把它放在 ../chrome-sandbox），再按 basename 认一次。
const CHROME_BINARIES: [&[u8]; 10] = [
    b"chrome",
    b"chromium",
    b"chromium-browser",
    b"google-chrome",
    b"google-chrome-stable",
    b"electron",
    b"brave",
    b"brave-browser",
    b"msedge",
    b"microsoft-edge",
];
const NO_SANDBOX: &[u8] = b"--no-sandbox";
/// Android seccomp 下 utility 子进程会 SIGSEGV；把 Network Service 收回浏览器
/// 进程是目前唯一稳定的兼容路径。
const NETWORK_IN_PROCESS: &[u8] = b"--enable-features=NetworkServiceInProcess2";
const NETWORK_IN_PROCESS_FEATURE: &[u8] = b"NetworkServiceInProcess2";
const IN_PROCESS_GPU: &[u8] = b"--in-process-gpu";
/// Electron 默认会触发 gnome-keyring 的新密钥环交互；容器里没有用户可操作的
/// 桌面会话时窗口会被模态框卡死。Chromium 自己的 basic store 不依赖 keyring。
const PASSWORD_STORE_BASIC: &[u8] = b"--password-store=basic";
const PASSWORD_STORE_PREFIX: &[u8] = b"--password-store=";
const ENABLE_FEATURES_PREFIX: &[u8] = b"--enable-features=";
const DISABLE_FEATURES_PREFIX: &[u8] = b"--disable-features=";
const OZONE_PLATFORM_PREFIX: &[u8] = b"--ozone-platform=";
const OZONE_WAYLAND: &[u8] = b"--ozone-platform=wayland";
/// QQ NT 3.2.x 的 Electron 在无 DRM render node 的 Wayland 会话里，快捷登录窗口
/// 不会创建 xdg_toplevel（首帧也不提交）；第二次启动只剩后台进程、没有窗口。
/// XWayland 的 x11 ozone 后端能正常建窗，快捷登录数据与流程都不变。
const QQ_BIN: &[u8] = b"/opt/QQ/qq";
const OZONE_X11: &[u8] = b"--ozone-platform=x11";

/// WPS Office 及其内嵌 Chromium（CEF）的辅助进程。
///
/// 无 DRM render node 的 Wayland 会话下，WPS/CEF 需要 XWayland 才能正常建窗；
/// CEF 的 GPU 进程在这台 Mali-G77 上也无法用设备级 PanVK 初始化，会反复报
/// `FATAL:gpu_data_manager_impl_private.cc GPU process isn't usable`，登录页先是
/// 白屏，超时后被 WPS 记为 -1002。这里分两层处理：WPS 进程在 XWayland 可用时
/// 切 GDK_BACKEND=x11；仅 CEF 子进程改用 WPS 自带的 SwiftShader ICD。
/// GNOME/桌面和其他应用仍使用 /etc/husk/gpu-env 里选定的设备级 Vulkan ICD。
const WPS_OFFICE_PREFIX: &[u8] = b"/opt/kingsoft/wps-office/office6/";
const CEF_HELPER: &[u8] = b"promecefpluginhost";

/// 这个 guest 可执行文件是否属于 WPS / CEF。
fn wps_prefers_x11_gdk(guest_path: &[u8]) -> bool {
    guest_path.starts_with(WPS_OFFICE_PREFIX) || basename(guest_path) == CEF_HELPER
}

/// 解析本地 X11 display（如 `:0`、`:0.0`、`unix:0`）并返回 display 号。
/// 远程/TCP display 不在这里处理，避免误判成 XWayland。
fn local_display_number(display: &[u8]) -> Option<usize> {
    let colon = display.iter().rposition(|b| *b == b':')?;
    if colon != 0 && &display[..colon] != b"unix" {
        return None;
    }
    let start = colon + 1;
    let mut i = start;
    let mut n = 0usize;
    while i < display.len() {
        let b = display[i];
        if b >= b'0' && b <= b'9' {
            n = n.checked_mul(10)?.checked_add((b - b'0') as usize)?;
            i += 1;
        } else {
            break;
        }
    }
    if i == start {
        return None;
    }
    if i < display.len() && display[i] != b'.' {
        return None;
    }
    Some(n)
}

/// XWayland 的本地 socket 是否还在。只在 socket 存在时切换 GDK 后端，
/// 其他设备/会话没有 XWayland 时保持原样，不影响原生 Wayland 路径。
unsafe fn x11_socket_exists(display: &[u8]) -> bool {
    let Some(n) = local_display_number(display) else {
        return false;
    };
    const PREFIX: &[u8] = b"/tmp/.X11-unix/X";
    let mut path = [0u8; 64];
    path[..PREFIX.len()].copy_from_slice(PREFIX);
    let mut k = PREFIX.len();

    let mut digits = [0u8; 20];
    let mut digits_n = 0usize;
    let mut v = n;
    if v == 0 {
        digits[0] = b'0';
        digits_n = 1;
    } else {
        while v > 0 {
            digits[digits_n] = b'0' + (v % 10) as u8;
            digits_n += 1;
            v /= 10;
        }
    }
    while digits_n > 0 {
        digits_n -= 1;
        path[k] = digits[digits_n];
        k += 1;
    }
    path_exists(&path[..k])
}

/// 给 WPS/CEF 选 X11 显示后端：只在 XWayland 确实存在时覆盖 GDK_BACKEND。
///
/// 返回 `Some(b"x11")` 表示 `ExecEnv::prepare` 应删掉原有 GDK_BACKEND 并追加
/// `GDK_BACKEND=x11`。本函数不改 Vulkan ICD / PanVK 变量；CEF 子进程的 ICD
/// 选择由 `wps_cef_icd_override` 单独处理。
pub unsafe fn wps_gdk_backend_override(
    guest_path: &[u8],
    source: *const *const CChar,
    self_env: *const *const CChar,
) -> Option<&'static [u8]> {
    if policy_off() || !wps_prefers_x11_gdk(guest_path) {
        return None;
    }
    if let Some(v) = crate::env_lookup_list(source, b"GDK_BACKEND") {
        if v == b"x11" {
            return None;
        }
    }
    let display = crate::env_lookup_list(source, b"DISPLAY")
        .or_else(|| crate::env_lookup_list(self_env, b"DISPLAY"))
        .or_else(|| crate::env_lookup(b"DISPLAY"))?;
    if !x11_socket_exists(display) {
        return None;
    }
    exec_log(&[b"inject", b"wps", b"GDK_BACKEND=x11", guest_path]);
    Some(b"x11")
}

/// WPS 登录页/内嵌网页由 CEF 承载，CEF 的 GPU 进程在这台 Mali-G77 上不能用
/// husk PanVK 正常初始化：会反复启动 GPU 进程并报
/// `FATAL:gpu_data_manager_impl_private.cc GPU process isn't usable`，随后登录窗
/// 只剩白色骨架，超时后 WPS 再写 `-1002`。
///
/// WPS 自带了一份 SwiftShader Vulkan ICD（只用它的 CEF 子进程，桌面和 WPS 主窗
/// 口仍走设备原生的 husk PanVK，不受影响）。只在 CEF 进程上把
/// `VK_ICD_FILENAMES` / `VK_DRIVER_FILES` 指向这份 ICD。
const WPS_CEF_ICD: &[u8] = b"/opt/kingsoft/wps-office/office6/addons/cef/vk_swiftshader_icd.json";
const WPS_CEF_BROWSER: &[u8] = b"/opt/kingsoft/wps-office/office6/wpsoffice";

/// WPS 的 CEF 浏览器进程命令行为：
///   `wpsoffice Run /opt/.../addons/kcef/libjsapibrowser.so --server=...`
/// 融合版 WPS 的主进程也可能叫 `wpsoffice`（带 `/prometheus` 等参数），不能
/// 把它的 Vulkan 也换成 SwiftShader，否则 WPS 主窗口会跟着变慢。
unsafe fn wps_is_cef_process(guest_path: &[u8], argv: *const *const CChar) -> bool {
    if basename(guest_path) == CEF_HELPER {
        return true;
    }
    if guest_path == WPS_CEF_BROWSER {
        let Some(n) = argv_len(argv) else {
            return false;
        };
        if !argv_has(argv, n, b"Run") {
            return false;
        }
        let mut i = 0usize;
        while i < n {
            if basename(cstr(*argv.add(i))) == b"libjsapibrowser.so" {
                return true;
            }
            i += 1;
        }
    }
    false
}

/// 给 WPS 的 CEF 子进程选 WPS 自带 SwiftShader ICD。
///
/// 返回值是 `VK_ICD_FILENAMES` / `VK_DRIVER_FILES` 的目标值；`ExecEnv::prepare`
/// 会删掉原来的设备级值，阻止 `/etc/husk/gpu-env` 的 FILL 规则补回 husk ICD，
/// 再把这两个变量写进去。
pub unsafe fn wps_cef_icd_override(
    guest_path: &[u8],
    argv: *const *const CChar,
) -> Option<&'static [u8]> {
    if policy_off() || !wps_is_cef_process(guest_path, argv) {
        return None;
    }
    if !path_exists(WPS_CEF_ICD) {
        exec_log(&[b"skip", b"wps-cef", b"swiftshader-icd-missing", guest_path]);
        return None;
    }
    exec_log(&[
        b"inject",
        b"wps-cef",
        b"VK_ICD_FILENAMES=swiftshader",
        guest_path,
    ]);
    Some(WPS_CEF_ICD)
}

const USE_GL_PREFIX: &[u8] = b"--use-gl=";
const DISABLE_GPU: &[u8] = b"--disable-gpu";

/// 会被视为「调用方已经指定了 profile」的参数。命中任意一个就不再注入。
const PROFILE_FLAGS: [&[u8]; 3] = [b"-profile", b"--profile", b"-P"];

/// 注入后的 argv。`ptrs` 为空表示「没改」，调用方用原 argv。
pub struct ExecArgs {
    ptrs: *mut *const CChar,
    strings: *mut u8,
}

impl ExecArgs {
    pub fn none() -> ExecArgs {
        ExecArgs {
            ptrs: core::ptr::null_mut(),
            strings: core::ptr::null_mut(),
        }
    }

    pub fn as_ptr(&self, fallback: *const *const CChar) -> *const *const CChar {
        if self.ptrs.is_null() {
            fallback
        } else {
            self.ptrs
        }
    }
}

impl Drop for ExecArgs {
    fn drop(&mut self) {
        unsafe {
            if !self.strings.is_null() {
                free(self.strings);
            }
            if !self.ptrs.is_null() {
                free(self.ptrs as *mut u8);
            }
        }
    }
}

unsafe fn cstr(p: *const CChar) -> &'static [u8] {
    if p.is_null() {
        return &[];
    }
    let mut n = 0usize;
    while n < PATH_MAX && *p.add(n) as u8 != 0 {
        n += 1;
    }
    core::slice::from_raw_parts(p as *const u8, n)
}

unsafe fn argv_len(argv: *const *const CChar) -> Option<usize> {
    if argv.is_null() {
        return None;
    }
    let mut n = 0usize;
    while n < MAX_ARGS {
        if (*argv.add(n)).is_null() {
            return Some(n);
        }
        n += 1;
    }
    None
}

unsafe fn argv_has(argv: *const *const CChar, n: usize, want: &[u8]) -> bool {
    let mut i = 0usize;
    while i < n {
        if cstr(*argv.add(i)) == want {
            return true;
        }
        i += 1;
    }
    false
}

/// 找最后一个以 `prefix` 开头的 argv 项。Chromium 对重复 switch 的取值行为
/// 依版本而异，统一按“最后一项生效”处理，避免把调用方的特性表覆盖掉。
unsafe fn argv_find_prefix(
    argv: *const *const CChar,
    n: usize,
    prefix: &[u8],
) -> Option<(usize, &'static [u8])> {
    let mut found = None;
    let mut i = 0usize;
    while i < n {
        let a = cstr(*argv.add(i));
        if a.len() >= prefix.len() && &a[..prefix.len()] == prefix {
            found = Some((i, a));
        }
        i += 1;
    }
    found
}

fn csv_has_token(list: &[u8], token: &[u8]) -> bool {
    let mut start = 0usize;
    while start <= list.len() {
        let end = list[start..]
            .iter()
            .position(|b| *b == b',')
            .map(|i| start + i)
            .unwrap_or(list.len());
        if &list[start..end] == token {
            return true;
        }
        if end == list.len() {
            break;
        }
        start = end + 1;
    }
    false
}

unsafe fn argv_has_csv_token(
    argv: *const *const CChar,
    n: usize,
    prefix: &[u8],
    token: &[u8],
) -> bool {
    let mut i = 0usize;
    while i < n {
        let a = cstr(*argv.add(i));
        if a.len() >= prefix.len()
            && &a[..prefix.len()] == prefix
            && csv_has_token(&a[prefix.len()..], token)
        {
            return true;
        }
        i += 1;
    }
    false
}

/// guest 路径是否存在（F_OK）。只用于「目录在才注入」的判断。
unsafe fn path_exists(guest: &[u8]) -> bool {
    if guest.len() + 1 >= PATH_MAX {
        return false;
    }
    let mut pz = [0u8; PATH_MAX];
    pz[..guest.len()].copy_from_slice(guest);
    let mut gp = [0u8; PATH_MAX];
    let n = match crate::abs_guest_raw(pz.as_ptr() as *const CChar, &mut gp) {
        Some(n) => n,
        None => return false,
    };
    let mut real = [0u8; PATH_MAX];
    let rn = match crate::mnt_real_path(&gp[..n], &mut real) {
        Some(rn) => rn,
        None => return false,
    };
    real[rn] = 0;
    crate::ret_or_errno(crate::syscall4(
        crate::SYS_FACCESSAT,
        crate::AT_FDCWD as usize,
        real.as_ptr() as usize,
        0, // F_OK
        0,
    )) == 0
}

unsafe fn policy_off() -> bool {
    match crate::env_lookup(b"NR_EXEC_POLICY_OFF") {
        Some(v) => matches!(
            v,
            b"1" | b"true" | b"TRUE" | b"True" | b"yes" | b"on" | b"ON"
        ),
        None => false,
    }
}

/// 把 `extra` 追加到 argv 末尾。
unsafe fn append(argv: *const *const CChar, n: usize, extra: &[&[u8]]) -> ExecArgs {
    let slots = match n.checked_add(extra.len()).and_then(|v| v.checked_add(1)) {
        Some(v) => v,
        None => return ExecArgs::none(),
    };
    let Some(ptr_bytes) = slots.checked_mul(core::mem::size_of::<*const CChar>()) else {
        return ExecArgs::none();
    };
    let mut strings_len = 0usize;
    for a in extra.iter() {
        match strings_len.checked_add(a.len() + 1) {
            Some(v) => strings_len = v,
            None => return ExecArgs::none(),
        }
    }
    let ptrs = malloc(ptr_bytes) as *mut *const CChar;
    if ptrs.is_null() {
        return ExecArgs::none();
    }
    let strings = if strings_len == 0 {
        core::ptr::null_mut()
    } else {
        malloc(strings_len)
    };
    if strings_len != 0 && strings.is_null() {
        free(ptrs as *mut u8);
        return ExecArgs::none();
    }
    let mut i = 0usize;
    while i < n {
        *ptrs.add(i) = *argv.add(i);
        i += 1;
    }
    let mut si = 0usize;
    for a in extra.iter() {
        let p = strings.add(si);
        core::ptr::copy_nonoverlapping(a.as_ptr(), p, a.len());
        si += a.len();
        *strings.add(si) = 0;
        si += 1;
        *ptrs.add(i) = p as *const CChar;
        i += 1;
    }
    *ptrs.add(i) = core::ptr::null();
    ExecArgs { ptrs, strings }
}

/// 把 `extra` 插到 argv[0] 之后。Chromium 的 zygote/utility 入口在部分
/// Electron 打包里只在前部开关阶段读取 `--no-sandbox`；追加到末尾会出现
/// “参数在 argv 里但 setuid sandbox 仍然启动”的假生效。
unsafe fn prepend(argv: *const *const CChar, n: usize, extra: &[&[u8]]) -> ExecArgs {
    let slots = match n.checked_add(extra.len()).and_then(|v| v.checked_add(1)) {
        Some(v) => v,
        None => return ExecArgs::none(),
    };
    let Some(ptr_bytes) = slots.checked_mul(core::mem::size_of::<*const CChar>()) else {
        return ExecArgs::none();
    };
    let mut strings_len = 0usize;
    for a in extra.iter() {
        match strings_len.checked_add(a.len() + 1) {
            Some(v) => strings_len = v,
            None => return ExecArgs::none(),
        }
    }
    let ptrs = malloc(ptr_bytes) as *mut *const CChar;
    if ptrs.is_null() {
        return ExecArgs::none();
    }
    let strings = if strings_len == 0 {
        core::ptr::null_mut()
    } else {
        malloc(strings_len)
    };
    if strings_len != 0 && strings.is_null() {
        free(ptrs as *mut u8);
        return ExecArgs::none();
    }
    let mut i = 0usize;
    if n > 0 {
        *ptrs.add(i) = *argv.add(0);
        i += 1;
    }
    let mut si = 0usize;
    for a in extra.iter() {
        let p = strings.add(si);
        core::ptr::copy_nonoverlapping(a.as_ptr(), p, a.len());
        si += a.len();
        *strings.add(si) = 0;
        si += 1;
        *ptrs.add(i) = p as *const CChar;
        i += 1;
    }
    let mut j = 1usize;
    while j < n {
        *ptrs.add(i) = *argv.add(j);
        i += 1;
        j += 1;
    }
    *ptrs.add(i) = core::ptr::null();
    ExecArgs { ptrs, strings }
}

/// 复制 argv，同时替换一项并把若干项插到 argv[0] 后。用于合并已有的
/// `--enable-features=`，既不丢调用方特性，也不制造重复 switch。
unsafe fn rewrite(
    argv: *const *const CChar,
    n: usize,
    extra: &[&[u8]],
    replace_at: usize,
    replace_value: &[u8],
) -> ExecArgs {
    if replace_at >= n {
        return ExecArgs::none();
    }
    let slots = match n.checked_add(extra.len()).and_then(|v| v.checked_add(1)) {
        Some(v) => v,
        None => return ExecArgs::none(),
    };
    let Some(ptr_bytes) = slots.checked_mul(core::mem::size_of::<*const CChar>()) else {
        return ExecArgs::none();
    };
    let mut strings_len = replace_value.len() + 1;
    for a in extra.iter() {
        match strings_len.checked_add(a.len() + 1) {
            Some(v) => strings_len = v,
            None => return ExecArgs::none(),
        }
    }
    let ptrs = malloc(ptr_bytes) as *mut *const CChar;
    if ptrs.is_null() {
        return ExecArgs::none();
    }
    let strings = malloc(strings_len);
    if strings.is_null() {
        free(ptrs as *mut u8);
        return ExecArgs::none();
    }
    let mut si = 0usize;
    let mut i = 0usize;
    if n > 0 {
        *ptrs.add(i) = *argv.add(0);
        i += 1;
    }
    for a in extra.iter() {
        let p = strings.add(si);
        core::ptr::copy_nonoverlapping(a.as_ptr(), p, a.len());
        si += a.len();
        *strings.add(si) = 0;
        si += 1;
        *ptrs.add(i) = p as *const CChar;
        i += 1;
    }
    let mut j = 1usize;
    while j < n {
        if j == replace_at {
            let p = strings.add(si);
            core::ptr::copy_nonoverlapping(replace_value.as_ptr(), p, replace_value.len());
            si += replace_value.len();
            *strings.add(si) = 0;
            si += 1;
            *ptrs.add(i) = p as *const CChar;
        } else {
            *ptrs.add(i) = *argv.add(j);
        }
        i += 1;
        j += 1;
    }
    *ptrs.add(i) = core::ptr::null();
    ExecArgs { ptrs, strings }
}

/// 这个 argv 描述的是一次「子进程」启动，而不是浏览器主进程。
///
/// Gecko 的渲染/GPU/RDD 进程都是同一个 `firefox-bin` 用 `-contentproc` 之类的
/// 参数再 exec 出来的。它们的 argv 里**没有** `-profile`（profile 由父进程通过
/// 管道/环境传下去），于是一条只认「有没有 profile 参数」的规则会给每个子进程
/// 都补上 `-profile <默认目录>` —— 子进程于是把自己当成一个新的浏览器实例去
/// 初始化 profile，直接 SIGSEGV。
///
/// 实测 PLE110 2026-12-05：`firefox --headless --screenshot` 每次都报
/// `process <pid> exited with status 139`、`Failed to launch tab subprocess`，
/// 换绝对独立的 profile 也一样；`NR_EXEC_POLICY_OFF=1` 立刻恢复正常出图。
/// 二分：统一接口之前的 loader（79989acd 之前）全部正常，之后全部 139。
unsafe fn argv_is_child(argv: *const *const CChar, n: usize) -> bool {
    let mut i = 0usize;
    while i < n {
        let a = cstr(*argv.add(i));
        if a == b"-contentproc" || a == b"-childID" || a == b"--childID" {
            return true;
        }
        // Chromium/Electron 风格：--type=renderer / --type=gpu-process / ...
        if a.len() > 7 && &a[..7] == b"--type=" {
            return true;
        }
        // Gecko 也认这种带类型前缀的形式。
        if a.len() > 11 && &a[..11] == b"--contentpr" {
            return true;
        }
        i += 1;
    }
    false
}

/// Firefox：统一 profile。缺了它，不同入口各建一份 profile，第二个入口会去抢
/// 同一份配置上的锁，得到一个「已在运行但没有响应」的死窗口。
///
/// **只对浏览器主进程补**：子进程由父进程指定 profile，补了反而会让它们
/// 各自初始化一份配置并崩溃（见 [`argv_is_child`]）。
unsafe fn firefox(argv: *const *const CChar) -> ExecArgs {
    let Some(n) = argv_len(argv) else {
        return ExecArgs::none();
    };
    if argv_is_child(argv, n) {
        return ExecArgs::none();
    }
    for f in PROFILE_FLAGS.iter() {
        if argv_has(argv, n, f) {
            return ExecArgs::none();
        }
    }
    if !path_exists(FIREFOX_PROFILE) {
        // 保底：profile 目录不在就不补，但必须留痕——否则「多入口抢锁」
        // 那个老毛病回来时，日志里什么都看不到。
        exec_log(&[b"skip", b"firefox", b"no-profile-dir", FIREFOX_BIN]);
        return ExecArgs::none();
    }
    let out = append(argv, n, &[b"-profile", FIREFOX_PROFILE]);
    if out.ptrs.is_null() {
        exec_log(&[b"skip", b"firefox", b"alloc-failed", FIREFOX_BIN]);
    } else {
        exec_log(&[b"inject", b"firefox", b"-profile", FIREFOX_BIN]);
    }
    out
}

/// 路径最后一段。
fn basename(p: &[u8]) -> &[u8] {
    let mut i = p.len();
    while i > 0 {
        if p[i - 1] == b'/' {
            return &p[i..];
        }
        i -= 1;
    }
    p
}

/// 决策日志：一行一条，落在 guest 的 `/tmp/nr-execpolicy.log`。
///
/// 存在的理由：今天这套「统一接口」已经两次需要靠事后推理才知道"到底补没补、
/// 补给了谁"。一条日志比一次二分便宜。默认开（每次注入一条，不刷屏）；
/// `NR_EXEC_POLICY_LOG=off` 关掉。
unsafe fn exec_log(parts: &[&[u8]]) {
    if let Some(v) = crate::env_lookup(b"NR_EXEC_POLICY_LOG") {
        if v == b"off" || v == b"0" || v == b"false" {
            return;
        }
    }
    let root = crate::guest_root();
    let suf = b"/tmp/nr-execpolicy.log";
    if root.is_empty() || root.len() + suf.len() + 1 >= PATH_MAX {
        return;
    }
    let mut p = [0u8; PATH_MAX];
    p[..root.len()].copy_from_slice(root);
    p[root.len()..root.len() + suf.len()].copy_from_slice(suf);
    p[root.len() + suf.len()] = 0;
    // O_WRONLY|O_CREAT|O_APPEND, 0644
    let fd = crate::syscall4(
        crate::SYS_OPENAT,
        crate::AT_FDCWD as usize,
        p.as_ptr() as usize,
        (1 | 0o100 | 0o2000) as usize,
        0o644,
    );
    if fd < 0 {
        return;
    }
    crate::write_all(fd as CInt, b"execpolicy|");
    let mut d = [0u8; 12];
    let mut v = crate::syscall4(crate::SYS_GETPID, 0, 0, 0, 0) as u64;
    let mut k = d.len();
    if v == 0 {
        k -= 1;
        d[k] = b'0';
    }
    while v > 0 {
        k -= 1;
        d[k] = b'0' + (v % 10) as u8;
        v /= 10;
    }
    crate::write_all(fd as CInt, b"pid=");
    crate::write_all(fd as CInt, &d[k..]);
    for part in parts.iter() {
        crate::write_all(fd as CInt, b"|");
        crate::write_all(fd as CInt, part);
    }
    crate::write_all(fd as CInt, b"\n");
    crate::syscall4(crate::SYS_CLOSE, fd as usize, 0, 0, 0);
}

/// 一次打开的 ELF 探测结果。一次 exec 只读一次目标文件，后续所有策略
/// （静态 ELF / 动态解释器 / Bun / Chromium 结构特征）共用同一份结果。
#[derive(Clone, Copy)]
pub struct ElfFacts {
    /// 前四个字节是 `\x7fELF`（保持旧 `is_elf` 的宽松语义）。
    pub is_elf: bool,
    /// ELF64 小端、程序头可读且没有 `PT_INTERP`。
    pub static_target: bool,
    /// 程序头里存在 `PT_INTERP`（需要本加载器接管的动态 ELF）。
    pub has_interp: bool,
    /// `.dynstr` 里带 Bun 的版本串 `BUN_1.`。
    pub is_bun: bool,
}

impl ElfFacts {
    pub fn none() -> ElfFacts {
        ElfFacts {
            is_elf: false,
            static_target: false,
            has_interp: false,
            is_bun: false,
        }
    }
}

const ELF_MAX_PHDRS: usize = 512;
const ELF_MAX_LOADS: usize = 8;
const PT_LOAD: u32 = 1;
const PT_DYNAMIC: u32 = 2;
const PT_INTERP: u32 = 3;
const DT_NULL: u64 = 0;
const DT_STRTAB: u64 = 5;
const DT_STRSZ: u64 = 10;
const ELF_MAX_DYNAMIC: u64 = 64 * 1024;
const ELF_MAX_DYNSTR: u64 = 4 * 1024 * 1024;

#[derive(Clone, Copy)]
struct ElfLoad {
    vaddr: u64,
    offset: u64,
    filesz: u64,
}

#[inline]
unsafe fn rd_u32(p: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([p[off], p[off + 1], p[off + 2], p[off + 3]])
}

#[inline]
unsafe fn rd_u64(p: &[u8], off: usize) -> u64 {
    u64::from_le_bytes([
        p[off],
        p[off + 1],
        p[off + 2],
        p[off + 3],
        p[off + 4],
        p[off + 5],
        p[off + 6],
        p[off + 7],
    ])
}

/// 在已打开的 ELF fd 上快速探测：ELF 头、程序头（一次批量 pread）、
/// `.dynamic` 与 `.dynstr`。所有失败路径 fail-open 为“判不出来”，不会误伤
/// 其他程序；也不会关闭调用方的 fd。
#[inline]
pub(crate) fn find_bun_marker(buf: &[u8]) -> bool {
    const PAT: &[u8] = b"BUN_1.";
    const B_WORD: u64 = 0x4242_4242_4242_4242;
    const ONES: u64 = 0x0101_0101_0101_0101;
    const HIGHS: u64 = 0x8080_8080_8080_8080;
    let n = buf.len();
    let mut p = 0usize;
    while p + 8 <= n {
        let w = u64::from_le_bytes([
            buf[p],
            buf[p + 1],
            buf[p + 2],
            buf[p + 3],
            buf[p + 4],
            buf[p + 5],
            buf[p + 6],
            buf[p + 7],
        ]);
        let x = w ^ B_WORD;
        if x.wrapping_sub(ONES) & !x & HIGHS != 0 {
            let mut q = 0usize;
            while q < 8 {
                let s = p + q;
                if buf[s] == b'B' && s + PAT.len() <= n && &buf[s..s + PAT.len()] == PAT {
                    return true;
                }
                q += 1;
            }
        }
        p += 8;
    }
    while p + PAT.len() <= n {
        if buf[p] == b'B' && &buf[p..p + PAT.len()] == PAT {
            return true;
        }
        p += 1;
    }
    false
}

/// 在已打开的 ELF fd 上快速探测：ELF 头、程序头（一次批量 pread）、
/// `.dynamic` 与 `.dynstr`。所有失败路径 fail-open 为“判不出来”，不会误伤
/// 其他程序；也不会关闭调用方的 fd。
pub unsafe fn probe_elf(fd: CInt) -> ElfFacts {
    let mut out = ElfFacts::none();
    if fd < 0 {
        return out;
    }
    let mut h = [0u8; 64];
    let got = crate::syscall4(
        crate::SYS_PREAD64,
        fd as usize,
        h.as_mut_ptr() as usize,
        64,
        0,
    );
    if got < 4 || h[0..4] != *b"\x7fELF" {
        return out;
    }
    out.is_elf = true;
    if got != 64 || h[4] != 2 || h[5] != 1 {
        return out;
    }
    let phoff = rd_u64(&h, 0x20);
    let phentsize = u16::from_le_bytes([h[0x36], h[0x37]]) as usize;
    let phnum = u16::from_le_bytes([h[0x38], h[0x39]]) as usize;
    if phentsize < 4 || phnum == 0 || phnum > ELF_MAX_PHDRS {
        return out;
    }

    let mut complete = true;
    let mut has_interp = false;
    let mut dyn_off = 0u64;
    let mut dyn_sz = 0u64;
    let mut has_dyn = false;
    let mut loads = [ElfLoad {
        vaddr: 0,
        offset: 0,
        filesz: 0,
    }; ELF_MAX_LOADS];
    let mut nloads = 0usize;
    let mut i = 0usize;

    if phentsize == 56 {
        // MaybeUninit: pread fills exactly `want` bytes before we build the
        // slice, so a 896-byte zero-fill (memset) per exec is wasted work.
        let mut ph_store = core::mem::MaybeUninit::<[u8; 56 * 16]>::uninit();
        let ph = ph_store.as_mut_ptr() as *mut u8;
        while i < phnum {
            let chunk = core::cmp::min(16, phnum - i);
            let want = chunk * 56;
            let off = match (i as u64)
                .checked_mul(56)
                .and_then(|v| phoff.checked_add(v))
            {
                Some(v) => v,
                None => {
                    complete = false;
                    break;
                }
            };
            let r = crate::syscall4(
                crate::SYS_PREAD64,
                fd as usize,
                ph as usize,
                want,
                off as usize,
            );
            if r != want as isize {
                complete = false;
                break;
            }
            let phs = core::slice::from_raw_parts(ph as *const u8, want);
            let mut k = 0usize;
            while k < chunk {
                let e = &phs[k * 56..(k + 1) * 56];
                let typ = rd_u32(e, 0);
                if typ == PT_INTERP {
                    has_interp = true;
                } else if typ == PT_DYNAMIC && !has_dyn {
                    has_dyn = true;
                    dyn_off = rd_u64(e, 8);
                    dyn_sz = rd_u64(e, 32);
                } else if typ == PT_LOAD && nloads < ELF_MAX_LOADS {
                    loads[nloads] = ElfLoad {
                        vaddr: rd_u64(e, 16),
                        offset: rd_u64(e, 8),
                        filesz: rd_u64(e, 32),
                    };
                    nloads += 1;
                }
                k += 1;
            }
            i += chunk;
        }
    } else {
        // 非标准程序头表大小：保留旧的保守判定（只读每个 entry 的类型）。
        let mut t = [0u8; 4];
        while i < phnum {
            let off = match (i as u64)
                .checked_mul(phentsize as u64)
                .and_then(|v| phoff.checked_add(v))
            {
                Some(v) => v,
                None => {
                    complete = false;
                    break;
                }
            };
            let r = crate::syscall4(
                crate::SYS_PREAD64,
                fd as usize,
                t.as_mut_ptr() as usize,
                4,
                off as usize,
            );
            if r != 4 {
                complete = false;
                break;
            }
            if rd_u32(&t, 0) == PT_INTERP {
                has_interp = true;
            }
            i += 1;
        }
    }

    out.has_interp = has_interp;
    out.static_target = complete && !has_interp;
    if complete && phentsize == 56 && has_dyn && dyn_sz >= 16 {
        out.is_bun = dynstr_has_bun(fd, dyn_off, dyn_sz, &loads[..nloads]);
    }
    out
}

/// 只在 `.dynstr` 里找 `BUN_1.`，不再盲目扫 ELF 头 512 KiB。
unsafe fn dynstr_has_bun(fd: CInt, dyn_off: u64, dyn_sz: u64, loads: &[ElfLoad]) -> bool {
    let limit = core::cmp::min(dyn_sz, ELF_MAX_DYNAMIC);
    let mut dbuf_store = core::mem::MaybeUninit::<[u8; 1024]>::uninit();
    let dbp = dbuf_store.as_mut_ptr() as *mut u8;
    let mut pos = 0u64;
    let mut strtab = 0u64;
    let mut strsz = 0u64;
    let mut done = false;
    while pos < limit && !done {
        let want = core::cmp::min(limit - pos, 1024) as usize;
        let off = match dyn_off.checked_add(pos) {
            Some(v) => v,
            None => break,
        };
        let r = crate::syscall4(
            crate::SYS_PREAD64,
            fd as usize,
            dbp as usize,
            want,
            off as usize,
        );
        if r < 16 {
            break;
        }
        let n = r as usize;
        let dbuf = core::slice::from_raw_parts(dbp as *const u8, n);
        let mut k = 0usize;
        while k + 16 <= n {
            let tag = rd_u64(dbuf, k);
            let val = rd_u64(dbuf, k + 8);
            k += 16;
            if tag == DT_NULL {
                done = true;
                break;
            }
            if tag == DT_STRTAB {
                strtab = val;
            } else if tag == DT_STRSZ {
                strsz = val;
            }
            if strtab != 0 && strsz != 0 {
                done = true;
                break;
            }
        }
        pos += ((n / 16) * 16) as u64;
    }
    if strtab == 0 || strsz == 0 || strsz > ELF_MAX_DYNSTR {
        return false;
    }
    let mut file_off = None;
    let mut li = 0usize;
    while li < loads.len() {
        let l = loads[li];
        if strtab >= l.vaddr {
            let delta = strtab - l.vaddr;
            if let Some(end) = delta.checked_add(strsz) {
                if end <= l.filesz {
                    if let Some(fo) = l.offset.checked_add(delta) {
                        file_off = Some(fo);
                        break;
                    }
                }
            }
        }
        li += 1;
    }
    let Some(fo) = file_off else {
        return false;
    };

    const PAT_LEN: usize = 6;
    const KEEP: usize = PAT_LEN - 1;
    const CHUNK: usize = 16384;
    let mut buf_store = core::mem::MaybeUninit::<[u8; CHUNK]>::uninit();
    let buf = buf_store.as_mut_ptr() as *mut u8;
    let mut carry = 0usize;
    let mut read_pos = 0u64;
    let mut left = strsz;
    while left > 0 {
        let want = core::cmp::min(left as usize, CHUNK - carry);
        let off = match fo.checked_add(read_pos) {
            Some(v) => v,
            None => break,
        };
        let r = crate::syscall4(
            crate::SYS_PREAD64,
            fd as usize,
            buf.add(carry) as usize,
            want,
            off as usize,
        );
        if r <= 0 {
            break;
        }
        let rn = r as usize;
        let filled = carry + rn;
        let slice = core::slice::from_raw_parts(buf as *const u8, filled);
        if find_bun_marker(slice) {
            return true;
        }
        read_pos += rn as u64;
        left -= rn as u64;
        let keep = core::cmp::min(filled, KEEP);
        if keep > 0 {
            core::ptr::copy(buf.add(filled - keep), buf, keep);
        }
        carry = keep;
    }
    false
}

/// 按 guest 路径打开目标（给 boot/publish 阶段的独立判定用）。
unsafe fn open_guest_target(guest: &[u8]) -> CInt {
    if guest.is_empty() || guest.len() + 1 >= PATH_MAX {
        return -1;
    }
    let mut pz = [0u8; PATH_MAX];
    pz[..guest.len()].copy_from_slice(guest);
    pz[guest.len()] = 0;
    let mut gp = [0u8; PATH_MAX];
    let n = match crate::abs_guest_raw(pz.as_ptr() as *const CChar, &mut gp) {
        Some(n) => n,
        None => return -1,
    };
    let mut real = [0u8; PATH_MAX];
    let rn = match crate::mnt_real_path(&gp[..n], &mut real) {
        Some(rn) => rn,
        None => return -1,
    };
    real[rn] = 0;
    crate::ret_or_errno(crate::syscall4(
        crate::SYS_OPENAT,
        crate::AT_FDCWD as usize,
        real.as_ptr() as usize,
        0o2000000, // O_RDONLY|O_CLOEXEC
        0,
    )) as CInt
}

/// 旧的路径版 ELF 魔数判定：仅用于没有已打开 fd 的兜底分支。
unsafe fn is_elf(guest: &[u8]) -> bool {
    let fd = open_guest_target(guest);
    if fd < 0 {
        return false;
    }
    let mut b = [0u8; 4];
    let r = crate::syscall4(crate::SYS_READ, fd as usize, b.as_mut_ptr() as usize, 4, 0);
    crate::syscall4(crate::SYS_CLOSE, fd as usize, 0, 0, 0);
    r == 4 && b == *b"\x7fELF"
}

/// 静态链接的 ELF：是 ELF，但**没有 `PT_INTERP`**。
///
/// 保守取值，全部 fail-open（判不出来就返回 false，按动态程序处理）：
/// 只认 64 位小端 ELF；`e_phnum` 上限 512；读失败一律 false。
pub unsafe fn static_elf(guest: &[u8]) -> bool {
    let fd = open_guest_target(guest);
    if fd < 0 {
        return false;
    }
    let facts = probe_elf(fd);
    crate::syscall4(crate::SYS_CLOSE, fd as usize, 0, 0, 0);
    facts.static_target
}

/// 命中静态 ELF 时留一条账，bisect 的时候最想知道的就是"这条有没有生效"。
pub unsafe fn log_static(guest: &[u8]) {
    exec_log(&[b"static-elf", b"real-paths", guest]);
}

/// Bun 运行时（Zig 写的 JS 运行时；`bun build --compile` 的单文件应用也内嵌它）。
///
/// 判定依据：ELF64 小端 + `.dynstr` 里出现 Bun 的符号版本串 `BUN_1.`
/// （bun 自身与 `bun build --compile` 产物都在 dynstr 里带它）。fail-open。
/// 相比旧版扫前 512 KiB，现在只读 `.dynamic`（1 KiB 左右）和 `.dynstr`（几十 KiB）。
pub unsafe fn bun_elf(guest: &[u8]) -> bool {
    let fd = open_guest_target(guest);
    if fd < 0 {
        return false;
    }
    let facts = probe_elf(fd);
    crate::syscall4(crate::SYS_CLOSE, fd as usize, 0, 0, 0);
    facts.is_bun
}

/// 命中 Bun 单文件应用时留一条账，bisect 用。
pub unsafe fn log_bun(guest: &[u8]) {
    exec_log(&[b"bun", b"real-paths", guest]);
}

/// Bun argv 里这一项要不要按 guest 路径处理：以 `/` 开头、不在 rootfs 内、
/// 不是共享存储/伪文件系统，且它本身或它的父目录在 guest 里存在。
/// 父目录存在这一条是为了 `--outfile /tmp/新文件` 这种「文件还没建」的路径。
unsafe fn bun_arg_is_guest_path(a: &[u8]) -> bool {
    if a.len() <= 1
        || a[0] != b'/'
        || crate::under_root(a)
        || crate::passthrough(a)
        || a.len() + crate::guest_root().len() >= PATH_MAX
    {
        return false;
    }
    if path_exists(a) {
        return true;
    }
    let mut d = a.len();
    while d > 1 && a[d - 1] != b'/' {
        d -= 1;
    }
    if d > 1 {
        return path_exists(&a[..d - 1]);
    }
    false
}

/// Bun 真实路径视图的 argv 部分：argv 里**按 guest 语义真实存在的绝对路径**
/// 换成 rootfs 真实路径。
///
/// Bun 打开脚本/输出目录用 raw syscall，命令行上传进来的 `/home/qwer/x.js`、
/// `--outfile /tmp/app` 不换就会 ENOENT。只改“以 `/` 开头且 guest 里确实存在”
/// 的参数（`path_exists` + 非共享存储/非伪文件系统），URL、正则、开关不动。
pub unsafe fn bun_argv(argv: *const *const CChar) -> ExecArgs {
    let Some(n) = argv_len(argv) else {
        return ExecArgs::none();
    };
    if n == 0 {
        return ExecArgs::none();
    }
    let root = crate::guest_root();
    if root.len() <= 1 {
        return ExecArgs::none();
    }
    let mut strings_len = 0usize;
    let mut i = 1usize;
    while i < n {
        let a = cstr(*argv.add(i));
        if bun_arg_is_guest_path(a) {
            strings_len += root.len() + a.len() + 1;
        }
        i += 1;
    }
    if strings_len == 0 {
        return ExecArgs::none();
    }
    let Some(ptr_bytes) = n
        .checked_add(1)
        .and_then(|v| v.checked_mul(core::mem::size_of::<*const CChar>()))
    else {
        return ExecArgs::none();
    };
    let ptrs = malloc(ptr_bytes) as *mut *const CChar;
    if ptrs.is_null() {
        return ExecArgs::none();
    }
    let strings = malloc(strings_len);
    if strings.is_null() {
        free(ptrs as *mut u8);
        return ExecArgs::none();
    }
    *ptrs.add(0) = *argv.add(0);
    let mut si = 0usize;
    i = 1;
    while i < n {
        let a = cstr(*argv.add(i));
        if bun_arg_is_guest_path(a) {
            let dst = strings.add(si);
            core::ptr::copy_nonoverlapping(root.as_ptr(), dst, root.len());
            core::ptr::copy_nonoverlapping(a.as_ptr(), dst.add(root.len()), a.len());
            si += root.len() + a.len();
            *strings.add(si) = 0;
            si += 1;
            *ptrs.add(i) = dst as *const CChar;
        } else {
            *ptrs.add(i) = *argv.add(i);
        }
        i += 1;
    }
    *ptrs.add(n) = core::ptr::null();
    ExecArgs { ptrs, strings }
}

/// 目标所在目录里有没有 `name`。
///
/// `dirfd >= 0` 时就是一次 `faccessat(dirfd, name)`；这个 dirfd 来自
/// `resolve_parent_follow`，已经是**最终目标所在目录**（符号链接已解开）。
/// 旧代码每条规则都从 guest 绝对路径重新走一遍 rootfd 路径解析，现在没有
/// 这个开销。`dirfd < 0` 才退回旧的路径拼接实现（under_root/兜底调用）。
unsafe fn entry_exists(dirfd: CInt, guest_path: &[u8], name: &[u8]) -> bool {
    if name.is_empty() {
        return false;
    }
    if dirfd >= 0 && name.len() + 1 < 160 {
        let mut nb = [0u8; 160];
        nb[..name.len()].copy_from_slice(name);
        nb[name.len()] = 0;
        return crate::ret_or_errno(crate::syscall4(
            crate::SYS_FACCESSAT,
            dirfd as usize,
            nb.as_ptr() as usize,
            0, // F_OK
            0,
        )) == 0;
    }
    if guest_path.len() < 2 {
        return false;
    }
    let mut i = guest_path.len();
    while i > 1 {
        i -= 1;
        if guest_path[i] == b'/' {
            let dir = &guest_path[..i];
            if dir.len() + 1 + name.len() < PATH_MAX {
                let mut pz = [0u8; PATH_MAX];
                pz[..dir.len()].copy_from_slice(dir);
                pz[dir.len()] = b'/';
                pz[dir.len() + 1..dir.len() + 1 + name.len()].copy_from_slice(name);
                return path_exists(&pz[..dir.len() + 1 + name.len()]);
            }
            return false;
        }
    }
    false
}

/// 已打开目标的探测快照。由 `execve` 在打开目标时一次构造，
/// 避免 Chromium 判定再重新解析路径、重新打开文件。
pub struct TargetProbe<'a> {
    pub dirfd: CInt,
    pub resolved_name: &'a [u8],
    pub is_elf: Option<bool>,
}

impl<'a> TargetProbe<'a> {
    pub fn none() -> TargetProbe<'a> {
        TargetProbe {
            dirfd: -1,
            resolved_name: &[],
            is_elf: None,
        }
    }
}

/// 这个二进制是不是 Chromium 系（Chrome / Chromium / Electron 应用）。
unsafe fn chromium_like(guest_path: &[u8], probe: &TargetProbe) -> bool {
    let given_base = basename(guest_path);
    let base = if probe.resolved_name.is_empty() {
        given_base
    } else {
        probe.resolved_name
    };
    if base == CHROME_CRASHPAD || given_base == CHROME_CRASHPAD {
        exec_log(&[b"skip", b"chromium", b"crashpad-helper", guest_path]);
        return false;
    }
    // 1) 同目录下有 chrome-sandbox —— Electron/Chromium 打包的通用特征。
    if entry_exists(probe.dirfd, guest_path, CHROME_SANDBOX_NAME) {
        // 保底：同目录有沙箱辅助程序，但目标不是 ELF（脚本/包装器）
        // 时不能补参，否则参数会落到脚本的 $1 上。
        let is_target_elf = match probe.is_elf {
            Some(v) => v,
            None => is_elf(guest_path),
        };
        if is_target_elf {
            return true;
        }
        exec_log(&[b"skip", b"chromium", b"dir/sandbox-but-not-elf", guest_path]);
        return false;
    }
    // 2) 名字兜底（给定名字或解链后的真实名字命中都算）。
    for b in CHROME_BINARIES.iter() {
        if base == *b || given_base == *b {
            return true;
        }
    }
    // 3) 结构特征：同目录有 Chromium 的资源包，或 Electron 的 `resources/app.asar`。
    if entry_exists(probe.dirfd, guest_path, b"chrome_100_percent.pak")
        || entry_exists(probe.dirfd, guest_path, b"resources/app.asar")
    {
        let is_target_elf = match probe.is_elf {
            Some(v) => v,
            None => is_elf(guest_path),
        };
        if is_target_elf {
            return true;
        }
        exec_log(&[b"skip", b"chromium", b"pak-but-not-elf", guest_path]);
    }
    false
}

/// 内嵌 Chromium 的辅助进程（CEF / QtWebEngine）。
///
/// 这批进程不在 `chromium_like()` 的名字表里：`promecefpluginhost` 是 WPS 的
/// CEF 助手，`QtWebEngineProcess` 是 QtWebEngine 的渲染/GPU 进程。它们同样按
/// Chromium 的规则解析沙箱开关，但容器里没有 user namespace / setuid sandbox，
/// 沙箱初始化必失败：轻则网页永远「加载中」，重则子进程被 Android seccomp 打死。
/// 所以 CEF / QtWebEngine 进程一律补 `--no-sandbox`，并带上
/// `--disable-gpu-sandbox`、`--disable-dev-shm-usage`（容器里 /dev/shm 很小），
/// 跟 chrome/electron 同一套通吃规则。
///
/// 结构识别只能认 CEF 独有的 `libcef.so`。`icudtl.dat` / `snapshot_blob.bin` /
/// `v8_context_snapshot.bin` 是 Chromium、Electron、CEF 共用的运行时文件，
/// 拿它们当 CEF 特征会把星火商城、写作（以及任何 Electron 应用）误判成 CEF，
/// 从而绕过 `chromium()` 的 `--disable-gpu` / `--in-process-gpu` /
/// `--ozone-platform=wayland` 注入，直接表现为 Electron 窗口空白。
const CEF_HELPERS: [&[u8]; 2] = [b"promecefpluginhost", b"QtWebEngineProcess"];
const CEF_RUNTIME_MARKER: &[u8] = b"libcef.so";
const ELECTRON_APP_MARKER: &[u8] = b"resources/app.asar";
const DISABLE_GPU_SANDBOX: &[u8] = b"--disable-gpu-sandbox";
const DISABLE_DEV_SHM: &[u8] = b"--disable-dev-shm-usage";

/// 这个二进制是不是 CEF / QtWebEngine 的 Chromium 子进程。
unsafe fn cef_like(guest_path: &[u8], probe: &TargetProbe) -> bool {
    let given_base = basename(guest_path);
    let base = if probe.resolved_name.is_empty() {
        given_base
    } else {
        probe.resolved_name
    };
    for b in CEF_HELPERS.iter() {
        if base == *b || given_base == *b {
            return true;
        }
    }
    // Electron / Chromium 自身（chrome-sandbox、resources/app.asar、Chromium 名字）
    // 绝不能走 CEF 分支：它们要走完整 chromium() 参数集。
    for b in CHROME_BINARIES.iter() {
        if base == *b || given_base == *b {
            return false;
        }
    }
    if !entry_exists(probe.dirfd, guest_path, CEF_RUNTIME_MARKER) {
        return false;
    }
    if entry_exists(probe.dirfd, guest_path, CHROME_SANDBOX_NAME)
        || entry_exists(probe.dirfd, guest_path, ELECTRON_APP_MARKER)
    {
        return false;
    }
    // 同目录有 libcef.so 且目标本身是 ELF 才算 CEF 助手；只有 ELF 才算，
    // 避免把脚本/包装器的参数当 Chromium 开关。
    match probe.is_elf {
        Some(v) => v,
        None => is_elf(guest_path),
    }
}

/// CEF / QtWebEngine 子进程：幂等补齐 `--no-sandbox` 等开关。
unsafe fn cef_helper(
    argv: *const *const CChar,
    guest_path: &[u8],
    probe: &TargetProbe,
) -> ExecArgs {
    let Some(n) = argv_len(argv) else {
        return ExecArgs::none();
    };
    if !cef_like(guest_path, probe) {
        return ExecArgs::none();
    }
    let mut extra: [&[u8]; 3] = [b""; 3];
    let mut extra_len = 0usize;
    if !argv_has(argv, n, NO_SANDBOX) {
        extra[extra_len] = NO_SANDBOX;
        extra_len += 1;
    }
    if !argv_has(argv, n, DISABLE_GPU_SANDBOX) {
        extra[extra_len] = DISABLE_GPU_SANDBOX;
        extra_len += 1;
    }
    if !argv_has(argv, n, DISABLE_DEV_SHM) {
        extra[extra_len] = DISABLE_DEV_SHM;
        extra_len += 1;
    }
    if extra_len == 0 {
        exec_log(&[b"skip", b"cef", b"already-configured", guest_path]);
        return ExecArgs::none();
    }
    let out = prepend(argv, n, &extra[..extra_len]);
    if out.ptrs.is_null() {
        exec_log(&[b"skip", b"cef", b"alloc-failed", guest_path]);
    } else {
        exec_log(&[
            b"inject",
            b"cef",
            b"--no-sandbox,--disable-gpu-sandbox,--disable-dev-shm-usage",
            guest_path,
        ]);
    }
    out
}

/// Chromium 系：每一次 exec 都必须带 `--no-sandbox`。
///
/// 为什么：这些发行版带一个 setuid 的 `chrome-sandbox` 辅助程序，启动时先检查
/// 它是不是 root:root + 4755；不是就直接 FATAL 自杀（SIGTRAP）。husk 的容器里
/// 没有 setuid 语义，这个检查永远过不了，于是所有 Chromium/Electron 应用
/// 一启动就 `Trace/breakpoint trap`。
///
/// 不能只给主进程加：真机 Electron 33.2.0 实测，主进程带 `--no-sandbox` 后
/// `--version` 正常，但创建 BrowserWindow 时 network service 子进程仍会崩溃并
/// 触发 SIGTRAP。Chromium 的 utility/zygote 路径未必把全局开关完整复制给
/// `/proc/self/exe` 的 re-exec，因此这里对主/子进程都做幂等补齐。
unsafe fn chromium(
    argv: *const *const CChar,
    guest_path: &[u8],
    probe: &TargetProbe,
    gpu_accel: bool,
) -> ExecArgs {
    let Some(n) = argv_len(argv) else {
        return ExecArgs::none();
    };
    if !chromium_like(guest_path, probe) {
        return ExecArgs::none();
    }
    let mut extra: [&[u8]; 6] = [b""; 6];
    let mut extra_len = 0usize;
    if !argv_has(argv, n, NO_SANDBOX) {
        extra[extra_len] = NO_SANDBOX;
        extra_len += 1;
    }
    if !argv_has(argv, n, IN_PROCESS_GPU) {
        extra[extra_len] = IN_PROCESS_GPU;
        extra_len += 1;
    }
    if argv_find_prefix(argv, n, PASSWORD_STORE_PREFIX).is_none() {
        extra[extra_len] = PASSWORD_STORE_BASIC;
        extra_len += 1;
    }
    // The native display backend on this device is Wayland. Electron's default
    // Ozone choice tries X11/GLX first, where EGL initialization fails. Respect
    // an explicit --ozone-platform=..., otherwise choose Wayland.
    //
    // QQ's quick-login window is the exception: on this Wayland stack its
    // Electron build never requests xdg_toplevel for the saved-login window, so
    // the second launch leaves only background processes. XWayland draws it and
    // keeps quick login intact.
    let ozone = if guest_path == QQ_BIN {
        OZONE_X11
    } else {
        OZONE_WAYLAND
    };
    if argv_find_prefix(argv, n, OZONE_PLATFORM_PREFIX).is_none() {
        extra[extra_len] = ozone;
        extra_len += 1;
    }
    // This Mesa/ANGLE combination has no usable Chromium EGL config. A plain
    // launch without --disable-gpu can exit before the workbench is interactive.
    // Keep hardware experiments available by respecting --disable-gpu/--use-gl,
    // and by the app-side A/B switch LINUXHUB_CHROMIUM_GPU=1 (default off).
    if !gpu_accel
        && !argv_has(argv, n, DISABLE_GPU)
        && argv_find_prefix(argv, n, USE_GL_PREFIX).is_none()
    {
        extra[extra_len] = DISABLE_GPU;
        extra_len += 1;
    }

    // --enable-features may already carry app-specific features. Merge our token
    // into the last occurrence instead of adding a duplicate switch (duplicates
    // are ambiguous: depending on the Chromium version, one of them wins).
    let mut replace_at = usize::MAX;
    let mut replace_buf = [0u8; PATH_MAX];
    let mut replace_len = 0usize;
    if argv_has_csv_token(argv, n, DISABLE_FEATURES_PREFIX, NETWORK_IN_PROCESS_FEATURE) {
        exec_log(&[
            b"skip",
            b"chromium",
            b"network-in-process-disabled",
            guest_path,
        ]);
    } else if let Some((idx, value)) = argv_find_prefix(argv, n, ENABLE_FEATURES_PREFIX) {
        let feature_value = &value[ENABLE_FEATURES_PREFIX.len()..];
        if !csv_has_token(feature_value, NETWORK_IN_PROCESS_FEATURE) {
            let prefix = ENABLE_FEATURES_PREFIX.len();
            let need = prefix + feature_value.len() + 1 + NETWORK_IN_PROCESS_FEATURE.len();
            if need < replace_buf.len() {
                replace_buf[..prefix].copy_from_slice(ENABLE_FEATURES_PREFIX);
                replace_buf[prefix..prefix + feature_value.len()].copy_from_slice(feature_value);
                replace_buf[prefix + feature_value.len()] = b',';
                let tail = prefix + feature_value.len() + 1;
                replace_buf[tail..tail + NETWORK_IN_PROCESS_FEATURE.len()]
                    .copy_from_slice(NETWORK_IN_PROCESS_FEATURE);
                replace_at = idx;
                replace_len = need;
            }
        }
    } else {
        extra[extra_len] = NETWORK_IN_PROCESS;
        extra_len += 1;
    }

    if extra_len == 0 && replace_at == usize::MAX {
        exec_log(&[b"skip", b"chromium", b"already-configured", guest_path]);
        return ExecArgs::none();
    }

    let out = if replace_at == usize::MAX {
        prepend(argv, n, &extra[..extra_len])
    } else {
        rewrite(
            argv,
            n,
            &extra[..extra_len],
            replace_at,
            &replace_buf[..replace_len],
        )
    };
    if out.ptrs.is_null() {
        exec_log(&[b"skip", b"chromium", b"alloc-failed", guest_path]);
    } else {
        let ozone_log: &[u8] = if guest_path == QQ_BIN {
            b"--ozone-platform=x11"
        } else {
            b"--ozone-platform=wayland"
        };
        exec_log(&[
            b"inject",
            b"chromium",
            ozone_log,
            b"--no-sandbox,--in-process-gpu,--password-store=basic,--disable-gpu",
            guest_path,
        ]);
    }
    out
}

/// 统一入口：`guest_path` 是这次 exec 要跑的 guest 绝对路径。
///
/// 返回值必须绑定到一个局部变量（它持有分配的内存），调用方用
/// [`ExecArgs::as_ptr`] 取真正的指针。
pub unsafe fn ensure_args(
    rfd: CInt,
    guest_path: &[u8],
    probe: &TargetProbe,
    argv: *const *const CChar,
    envp: *const *const CChar,
) -> ExecArgs {
    if argv.is_null() {
        return ExecArgs::none();
    }
    if policy_off() {
        // 整层被关掉时也留一条：bisect 的时候最想知道的就是"到底关没关"。
        exec_log(&[b"off", b"env", b"NR_EXEC_POLICY_OFF", guest_path]);
        return ExecArgs::none();
    }
    if guest_path == FIREFOX_BIN || guest_path == FIREFOX_BIN_REAL {
        return firefox(argv);
    }
    // VS Code's `code` launcher reuses the Electron binary as Node
    // (`ELECTRON_RUN_AS_NODE=1`) for its CLI and helper processes. In that mode
    // Chromium switches are ordinary Node options; injecting them makes
    // `code --version` fail with "bad option: --no-sandbox".
    let run_as_node = matches!(
        crate::env_lookup_list(envp, b"ELECTRON_RUN_AS_NODE"),
        Some(v) if v == b"1" || v == b"true" || v == b"yes" || v == b"on"
    );
    // ELECTRON_RUN_AS_NODE is inherited by ordinary child processes too.
    // Skip only when the exec target itself is a Chromium-family ELF; logging
    // every `cat`, `git`, or `bwrap` as a Chromium skip hid the real ambiguity.
    if run_as_node && chromium_like(guest_path, probe) {
        exec_log(&[b"skip", b"chromium", b"electron-run-as-node", guest_path]);
        return ExecArgs::none();
    }
    // B6：App 端 "Chromium 硬件加速（实验）" 开关通过这个环境变量下发。
    // 默认（0/未设置）仍然注入 --disable-gpu，保持已验证路径。
    let chromium_gpu_accel = matches!(
        crate::env_lookup_list(envp, b"LINUXHUB_CHROMIUM_GPU"),
        Some(v) if v == b"1" || v == b"true" || v == b"yes" || v == b"on"
    );
    let cef = cef_helper(argv, guest_path, probe);
    if !cef.ptrs.is_null() {
        return cef;
    }
    let direct = chromium(argv, guest_path, probe, chromium_gpu_accel);
    if !direct.ptrs.is_null() {
        return direct;
    }
    // 正常路径在 execve 里已经用 resolve_parent_follow 解开了最终符号链接，
    // 上面的 probe 就是最终目标所在目录，不需要再走一遍解析。只有调用方
    // 没提供 probe（under_root 等罕见路径）才保留旧兜底。
    if probe.dirfd < 0 {
        let mut resolved = [0u8; PATH_MAX];
        if let Some(n) = crate::exec_policy_resolved_path(rfd, guest_path, &mut resolved) {
            if n != guest_path.len() || &resolved[..n] != guest_path {
                let rp = TargetProbe {
                    dirfd: -1,
                    resolved_name: &resolved[..n],
                    is_elf: probe.is_elf,
                };
                if run_as_node && chromium_like(&resolved[..n], &rp) {
                    exec_log(&[
                        b"skip",
                        b"chromium",
                        b"electron-run-as-node",
                        &resolved[..n],
                    ]);
                    return ExecArgs::none();
                }
                let resolved_args = chromium(argv, &resolved[..n], &rp, chromium_gpu_accel);
                if !resolved_args.ptrs.is_null() {
                    return resolved_args;
                }
            }
        }
    }
    ExecArgs::none()
}
