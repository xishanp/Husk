//! 设备 MediaCodec 能力 → VA profile 列表（C8）。
//!
//! 以前 `PROFILE_LIST` 写死 `[H264Main, H264High, H264ConstrainedBaseline]`：
//! 不管这台设备的解码器实际声明支持什么，都报这三个。现在宿主用
//! `MediaCodecList` 枚举出每个解码器的 MIME + profileLevels，写进
//! guest 的 `run/husk/media-codecs.txt`，这里按它决定报哪些 profile：
//!
//!   - 只报「本驱动的 H.264 解码路径能解 + 设备解码器声明支持」的 profile；
//!   - 设备根本没有 `video/avc` 解码器 → 报空列表（`vaCreateConfig` 返回
//!     `VA_STATUS_ERROR_UNSUPPORTED_PROFILE`），应用据此回退软解，不再撒谎；
//!   - 能力文件缺失/不是已知格式（宿主还没跑过探测）→ 沿用旧默认列表，保持兼容。
//!
//! 文件格式（制表符分隔，宿主 `app-rs/src/caps.rs` 写）：
//!   `# husk-media-codecs v1`
//!   `codec\t<video/avc>\t<decoder|encoder>\t<组件名>\thardware=<0|1>\tprofiles=<p1,p2,...>`

use crate::va_bindings::*;

/// Android `MediaCodecInfo.CodecProfileLevel` 里的 AVC profile 常量。
const AVC_PROFILE_BASELINE: i32 = 0x01;
const AVC_PROFILE_MAIN: i32 = 0x02;
const AVC_PROFILE_HIGH: i32 = 0x08;
const AVC_PROFILE_CONSTRAINED_BASELINE: i32 = 0x10000;
const AVC_PROFILE_CONSTRAINED_HIGH: i32 = 0x80000;

/// 能力文件缺失时的兼容默认值（= 0.0.63 及以前写死的列表）。
///
/// `VAProfileH264Baseline` (5) 不列：libva 1.20 没有它的名字，`vainfo` 会打印
/// `<unknown profile>`，而 constrained baseline 覆盖所有 baseline 码流。
/// HEVC 不列：本驱动没有 VPS/SPS/PPS 合成，报了也解不了。
pub const DEFAULT_PROFILES: [VAProfile; 3] = [
    VAProfile_VAProfileH264Main,
    VAProfile_VAProfileH264High,
    VAProfile_VAProfileH264ConstrainedBaseline,
];

/// 本驱动能解的 VA profile，输出按这个固定顺序。
const SUPPORTED_ORDER: [VAProfile; 3] = [
    VAProfile_VAProfileH264ConstrainedBaseline,
    VAProfile_VAProfileH264Main,
    VAProfile_VAProfileH264High,
];

/// 把 Android AVC profile 常量映射成本驱动认识的 VA profile。
/// 不认识的（High10 / High422 / High444 等）返回 None：本驱动只有 8-bit NV12 路径。
pub fn map_avc_profile(android: i32) -> Option<VAProfile> {
    match android {
        AVC_PROFILE_BASELINE | AVC_PROFILE_CONSTRAINED_BASELINE => {
            Some(VAProfile_VAProfileH264ConstrainedBaseline)
        }
        AVC_PROFILE_MAIN => Some(VAProfile_VAProfileH264Main),
        AVC_PROFILE_HIGH | AVC_PROFILE_CONSTRAINED_HIGH => Some(VAProfile_VAProfileH264High),
        _ => None,
    }
}

/// 解析宿主写的 `media-codecs.txt`。
///
/// 返回 `None`：文件里没有任何 `codec\t` 行（不是认识的格式）→ 调用方用默认值。
/// 返回 `Some(list)`：按能力算出的列表；设备没有 `video/avc` 解码器时是空 Vec。
pub fn profiles_from_capabilities(text: &str) -> Option<Vec<VAProfile>> {
    let mut saw_any_codec = false;
    let mut saw_avc_decoder = false;
    let mut hardware_profiles: Vec<i32> = Vec::new();
    let mut software_profiles: Vec<i32> = Vec::new();
    for raw in text.lines() {
        let line = raw.trim_end_matches('\r');
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.first().copied() != Some("codec") || cols.len() < 6 {
            continue;
        }
        saw_any_codec = true;
        if cols[1] != "video/avc" || cols[2] != "decoder" {
            continue;
        }
        saw_avc_decoder = true;
        let hardware = cols[4]
            .strip_prefix("hardware=")
            .map(|v| v == "1")
            .unwrap_or(false);
        let profiles: Vec<i32> = cols[5]
            .strip_prefix("profiles=")
            .unwrap_or("")
            .split(',')
            .filter_map(|v| v.trim().parse::<i32>().ok())
            .collect();
        if hardware {
            hardware_profiles.extend(profiles);
        } else {
            software_profiles.extend(profiles);
        }
    }
    if !saw_any_codec {
        return None;
    }
    if !saw_avc_decoder {
        return Some(Vec::new());
    }
    // 有硬解就只信硬解：AOSP 软件解码器永远在，不代表这台设备的能力。
    let source = if hardware_profiles.is_empty() {
        &software_profiles
    } else {
        &hardware_profiles
    };
    if source.is_empty() {
        // 解码器在，但没报任何 profile：别把本来能用的设备阉掉，沿用默认列表。
        return Some(DEFAULT_PROFILES.to_vec());
    }
    let mapped: Vec<VAProfile> = source.iter().filter_map(|p| map_avc_profile(*p)).collect();
    let mut out = Vec::new();
    for profile in SUPPORTED_ORDER {
        if mapped.contains(&profile) {
            out.push(profile);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_android_avc_profiles() {
        assert_eq!(
            map_avc_profile(AVC_PROFILE_BASELINE),
            Some(VAProfile_VAProfileH264ConstrainedBaseline)
        );
        assert_eq!(
            map_avc_profile(AVC_PROFILE_CONSTRAINED_BASELINE),
            Some(VAProfile_VAProfileH264ConstrainedBaseline)
        );
        assert_eq!(
            map_avc_profile(AVC_PROFILE_MAIN),
            Some(VAProfile_VAProfileH264Main)
        );
        assert_eq!(
            map_avc_profile(AVC_PROFILE_HIGH),
            Some(VAProfile_VAProfileH264High)
        );
        assert_eq!(
            map_avc_profile(AVC_PROFILE_CONSTRAINED_HIGH),
            Some(VAProfile_VAProfileH264High)
        );
        // 10-bit / 4:2:2 / 4:4:4 不在本驱动能力内，不广告。
        assert_eq!(map_avc_profile(0x10), None);
        assert_eq!(map_avc_profile(0x20), None);
        assert_eq!(map_avc_profile(0x40), None);
    }

    #[test]
    fn missing_or_unknown_file_falls_back_to_default() {
        assert_eq!(profiles_from_capabilities(""), None);
        assert_eq!(profiles_from_capabilities("# husk-media-codecs v1\n"), None);
        assert_eq!(profiles_from_capabilities("garbage line\n"), None);
    }

    #[test]
    fn device_without_avc_decoder_advertises_nothing() {
        let text = "# husk-media-codecs v1\n\
                    codec\tvideo/hevc\tdecoder\tc2.mtk.hevc.decoder\thardware=1\tprofiles=1,2\n";
        assert_eq!(profiles_from_capabilities(text), Some(Vec::new()));
    }

    #[test]
    fn hardware_profiles_win_over_software_and_are_ordered() {
        let text = "# husk-media-codecs v1\n\
                    codec\tvideo/avc\tdecoder\tc2.android.avc.decoder\thardware=0\tprofiles=1,2,8,65536\n\
                    codec\tvideo/avc\tdecoder\tc2.mtk.avc.decoder\thardware=1\tprofiles=8,2\n\
                    codec\tvideo/hevc\tdecoder\tc2.mtk.hevc.decoder\thardware=1\tprofiles=1\n";
        assert_eq!(
            profiles_from_capabilities(text),
            Some(vec![
                VAProfile_VAProfileH264Main,
                VAProfile_VAProfileH264High
            ])
        );
    }

    #[test]
    fn decoder_without_profile_list_keeps_default() {
        let text = "codec\tvideo/avc\tdecoder\tc2.mtk.avc.decoder\thardware=1\tprofiles=\n";
        assert_eq!(
            profiles_from_capabilities(text),
            Some(DEFAULT_PROFILES.to_vec())
        );
    }

    #[test]
    fn only_unsupported_profiles_yields_empty_list() {
        // 设备只报 High10/High422（本驱动解不了）→ 不广告任何 profile，让应用回退软解。
        let text = "codec\tvideo/avc\tdecoder\tc2.mtk.avc.decoder\thardware=1\tprofiles=16,32,64\n";
        assert_eq!(profiles_from_capabilities(text), Some(Vec::new()));
    }
}
