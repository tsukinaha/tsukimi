pub fn match_video_upscale<'a>(matcher: i32) -> &'a str {
    match matcher {
        0 => "lanczos",
        1 => "bilinear",
        2 => "ewa_lanczos",
        3 => "mitchell",
        4 => "hermite",
        5 => "oversample",
        6 => "linear",
        7 => "ewa_hanning",
        _ => "ewa_lanczossharp",
    }
}

pub fn match_video_downscale<'a>(matcher: i32) -> &'a str {
    match matcher {
        0 => "hermite",
        1 => "mitchell",
        2 => "lanczos",
        3 => "bilinear",
        4 => "ewa_lanczos",
        5 => "catmull_rom",
        _ => "spline36",
    }
}

pub fn match_video_cscale<'a>(matcher: i32) -> &'a str {
    match matcher {
        0 => "",
        1 => "bilinear",
        2 => "lanczos",
        3 => "ewa_lanczos",
        4 => "mitchell",
        5 => "spline36",
        6 => "catmull_rom",
        _ => "ewa_lanczossharp",
    }
}

pub fn match_dither<'a>(matcher: i32) -> &'a str {
    match matcher {
        1 => "ordered",
        2 => "error-diffusion",
        3 => "no",
        _ => "fruit",
    }
}

pub fn match_tone_mapping<'a>(matcher: i32) -> &'a str {
    match matcher {
        1 => "bt.2390",
        2 => "spline",
        3 => "st2094-40",
        4 => "st2094-10",
        5 => "bt.2446a",
        6 => "reinhard",
        7 => "hable",
        8 => "mobius",
        9 => "clip",
        10 => "gamma",
        11 => "linear",
        _ => "auto",
    }
}

pub fn match_hdr_compute_peak<'a>(matcher: i32) -> &'a str {
    match matcher {
        1 => "yes",
        2 => "no",
        _ => "auto",
    }
}

pub fn match_target_peak(nits: i32) -> String {
    if nits < 10 {
        "auto".to_string()
    } else {
        nits.clamp(10, 10000).to_string()
    }
}

pub fn match_video_sync<'a>(matcher: i32) -> &'a str {
    match matcher {
        1 => "display-resample",
        2 => "display-resample-vdrop",
        3 => "display-resample-desync",
        4 => "display-tempo",
        5 => "display-adrop",
        6 => "display-vdrop",
        7 => "display-desync",
        8 => "desync",
        _ => "audio",
    }
}

pub fn match_interpolation<'a>(matcher: i32) -> &'a str {
    match matcher {
        1 => "yes",
        2 => "motion",
        _ => "no",
    }
}

pub fn match_tscale<'a>(matcher: i32) -> &'a str {
    match matcher {
        1 => "linear",
        2 => "catmull_rom",
        3 => "mitchell",
        4 => "spline16",
        5 => "spline36",
        6 => "bicubic",
        7 => "hermite",
        8 => "gaussian",
        9 => "box",
        10 => "nearest",
        _ => "oversample",
    }
}

pub fn match_motion_algo<'a>(matcher: i32) -> &'a str {
    match matcher {
        1 => "visualize",
        _ => "gather",
    }
}

pub fn match_motion_visualize<'a>(matcher: i32) -> &'a str {
    match matcher {
        1 => "quality",
        2 => "occlusion",
        _ => "flow",
    }
}

pub fn match_motion_pyramid_levels(levels: i32) -> String {
    if levels <= 0 {
        "auto".to_string()
    } else {
        levels.clamp(1, 16).to_string()
    }
}

pub fn match_sub_ass_override<'a>(matcher: i32) -> &'a str {
    match matcher {
        1 => "yes",
        2 => "no",
        3 => "force",
        4 => "strip",
        _ => "scale",
    }
}

pub fn match_audio_channels<'a>(matcher: i32) -> &'a str {
    match matcher {
        1 => "auto-safe",
        2 => "mono",
        3 => "stereo",
        _ => "auto",
    }
}

pub fn match_sub_border_style<'a>(matcher: i32) -> &'a str {
    match matcher {
        1 => "opaque-box",
        2 => "background-box",
        _ => "outline-and-shadow",
    }
}

#[cfg(target_os = "linux")]
pub fn match_hwdec_interop<'a>(matcher: i32) -> &'a str {
    match matcher {
        0 => "no",
        1 => "auto-safe",
        2 => "vaapi",
        _ => "no",
    }
}

#[cfg(target_os = "windows")]
pub fn match_hwdec_interop<'a>(matcher: i32) -> &'a str {
    match matcher {
        0 => "no",
        1 | 2 => "auto-safe,auto-copy-safe",
        _ => "auto-safe,auto-copy-safe",
    }
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn match_hwdec_interop<'a>(matcher: i32) -> &'a str {
    match matcher {
        0 => "no",
        1 | 2 => "auto-copy-safe",
        _ => "auto-copy-safe",
    }
}
