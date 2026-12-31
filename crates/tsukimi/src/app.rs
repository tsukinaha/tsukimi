use adw::{
    prelude::*,
    subclass::prelude::*,
};
use gtk::glib;

mod imp {
    use std::cell::{
        Cell,
        OnceCell,
    };

    use gtk::{
        CssProvider,
        gdk::{
            Display,
            RGBA,
        },
    };
    use once_cell::sync::Lazy;
    use url::Url;

    use crate::{
        client::jellyfin_client::{
            DEVICE_ID,
            JELLYFIN_CLIENT,
        },
        ui::{
            SETTINGS,
            match_audio_channels,
            match_dither,
            match_hdr_compute_peak,
            match_interpolation,
            match_motion_algo,
            match_motion_pyramid_levels,
            match_motion_visualize,
            match_sub_ass_override,
            match_sub_border_style,
            match_target_peak,
            match_tone_mapping,
            match_tscale,
            match_video_cscale,
            match_video_downscale,
            match_video_sync,
            match_video_upscale,
        },
    };

    use super::*;

    const MAX_VOLUME: i64 = 100;

    #[derive(Debug, Default)]
    pub struct TsukimiApplication {
        accent_provider: OnceCell<CssProvider>,
        accent_provider_added: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TsukimiApplication {
        const NAME: &'static str = "TsukimiApplication";
        type Type = super::TsukimiApplication;
        type ParentType = adw::Application;
    }

    impl ObjectImpl for TsukimiApplication {
        fn constructed(&self) {
            self.parent_constructed();
            self.update_accent_provider();
            #[cfg(target_os = "windows")]
            self.update_ui_font_size();

            SETTINGS.connect_changed(
                Some("use-custom-accent-color"),
                glib::clone!(
                    #[weak(rename_to = obj)]
                    self.obj(),
                    move |_, _| obj.imp().update_accent_provider()
                ),
            );
            SETTINGS.connect_changed(
                Some("accent-color-code"),
                glib::clone!(
                    #[weak(rename_to = obj)]
                    self.obj(),
                    move |_, _| obj.imp().update_accent_provider()
                ),
            );
            #[cfg(target_os = "windows")]
            SETTINGS.connect_changed(
                Some("ui-font-size"),
                glib::clone!(
                    #[weak(rename_to = obj)]
                    self.obj(),
                    move |_, _| obj.imp().update_ui_font_size()
                ),
            );

            configure_mpv();

            let obj = self.obj();
            obj.set_application_id(Some(crate::APP_ID));
            obj.set_resource_base_path(Some(crate::APP_RESOURCE_PATH));

            obj.set_accels_for_action("win.about", &["<Ctrl>N"]);
        }
    }

    impl ApplicationImpl for TsukimiApplication {
        fn activate(&self) {
            self.parent_activate();

            let Some(window) = self.obj().active_window() else {
                return;
            };

            window.present();
        }

        fn startup(&self) {
            self.parent_startup();

            // Eagerly initialize `DEVICE_ID` and `JELLYFIN_CLIENT` because they depend on `SETTINGS`, which can only be accessed from the main thread.
            // If either is first accessed inside `spawn_tokio`, the application will panic.
            Lazy::force(&DEVICE_ID);
            Lazy::force(&JELLYFIN_CLIENT);

            let window = crate::Window::new(&self.obj());
            window.load_window_state();
            window.present();
        }
    }

    impl GtkApplicationImpl for TsukimiApplication {}

    impl AdwApplicationImpl for TsukimiApplication {}

    impl TsukimiApplication {
        fn update_accent_provider(&self) {
            let display = Display::default().expect("Could not connect to a display.");

            if !SETTINGS.use_custom_accent_color() {
                if let Some(provider) = self.accent_provider.get()
                    && self.accent_provider_added.get()
                {
                    gtk::style_context_remove_provider_for_display(&display, provider);
                    self.accent_provider_added.set(false);
                }
                return;
            }

            let provider = self.accent_provider.get_or_init(CssProvider::new);
            let accent_color = SETTINGS.accent_color_code();
            let accent_fg_color = readable_foreground_color(&accent_color);

            provider.load_from_string(&format!(
                "
                @define-color accent_color {accent_color};
                @define-color accent_bg_color {accent_color};
                @define-color accent_fg_color {accent_fg_color};

                :root {{
                    --accent-color:{accent_color};
                    --accent-bg-color:{accent_color};
                    --accent-fg-color:{accent_fg_color};
                }}",
            ));

            if !self.accent_provider_added.get() {
                gtk::style_context_add_provider_for_display(
                    &display,
                    provider,
                    gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
                );
                self.accent_provider_added.set(true);
            }
        }

        #[cfg(target_os = "windows")]
        fn update_ui_font_size(&self) {
            let Some(settings) = gtk::Settings::default() else {
                return;
            };
            let base = default_ui_font_name(&settings);
            let size = SETTINGS.ui_font_size();
            if size <= 0 {
                settings.set_gtk_font_name(Some(base));
            } else {
                let overridden = font_name_with_size(base, size);
                settings.set_gtk_font_name(Some(&overridden));
            }
        }
    }

    fn configure_mpv() {
        mutsumi::set_mpv_initializer(|init| {
            init.set_option("input-vo-keyboard", true)?;
            init.set_option("input-default-bindings", true)?;

            if SETTINGS.mpv_config() {
                init.set_option("config", true)?;
                init.set_option("config-dir", SETTINGS.mpv_config_dir().as_str())?;
            }

            init.set_option(
                "hwdec",
                crate::ui::match_hwdec_interop(SETTINGS.mpv_hwdec()),
            )?;

            #[cfg(target_os = "linux")]
            match SETTINGS.mpv_renderer() {
                1 => {
                    init.set_option("gpu-context", "waylandvk")?;
                }
                2 => {
                    init.set_option("gpu-context", "wayland")?;
                }
                3 => {
                    init.set_option("vo", "wlshm")?;
                    init.set_option("hwdec", "auto-copy-safe")?;
                }
                _ => (),
            }

            init.set_option("user-agent", crate::USER_AGENT.as_str())?;
            init.set_option("video-timing-offset", 0_i64)?;
            init.set_option("osc", false)?;
            init.set_option("osd-level", 0_i64)?;

            let set_optional = |name: &str, value: &str| {
                if let Err(e) = init.set_option(name, value) {
                    tracing::debug!("Skipping unsupported mpv option {name}={value}: {e}");
                }
            };

            init.set_option("speed", SETTINGS.mpv_playback_speed())?;
            let demuxer_max_bytes = format!("{}MiB", SETTINGS.mpv_cache_size());
            init.set_option("demuxer-max-bytes", demuxer_max_bytes.as_str())?;
            init.set_option("cache-secs", SETTINGS.mpv_cache_time() as f64)?;
            init.set_option("volume-max", MAX_VOLUME)?;
            init.set_option("volume", SETTINGS.mpv_default_volume() as i64)?;

            // Subtitles
            init.set_option("sub-bold", SETTINGS.mpv_subtitle_bold())?;
            init.set_option("sub-italic", SETTINGS.mpv_subtitle_italic())?;
            init.set_option(
                "sub-justify",
                match SETTINGS.mpv_subtitle_justify() {
                    0 => "left",
                    2 => "right",
                    _ => "center",
                },
            )?;
            init.set_option("sub-pos", SETTINGS.mpv_subtitle_position() as f64)?;
            init.set_option("sub-font-size", SETTINGS.mpv_subtitle_size() as f64)?;
            init.set_option("sub-scale", SETTINGS.mpv_subtitle_scale())?;
            init.set_option("sub-font", SETTINGS.mpv_subtitle_font().as_str())?;
            init.set_option(
                "sub-border-style",
                match_sub_border_style(SETTINGS.mpv_subtitle_border_style()),
            )?;
            init.set_option(
                "sub-border-size",
                SETTINGS.mpv_subtitle_border_size() as f64,
            )?;
            init.set_option(
                "sub-shadow-offset",
                SETTINGS.mpv_subtitle_shadow_offset() as f64,
            )?;
            init.set_option(
                "stretch-image-subs-to-screen",
                SETTINGS.mpv_subtitle_stretch_image_subs_to_screen(),
            )?;
            init.set_option("sub-delay", SETTINGS.mpv_subtitle_delay() as f64 / 1000.0)?;
            init.set_option("sub-speed", SETTINGS.mpv_subtitle_speed())?;
            init.set_option(
                "sub-ass-override",
                match_sub_ass_override(SETTINGS.mpv_subtitle_ass_override()),
            )?;
            init.set_option("sub-use-margins", SETTINGS.mpv_subtitle_use_margins())?;
            init.set_option(
                "sub-ass-force-margins",
                SETTINGS.mpv_subtitle_ass_force_margins(),
            )?;

            let sub_color =
                settings_color_to_mpv(SETTINGS.mpv_subtitle_text_color(), (1.0, 1.0, 1.0, 1.0));
            let sub_border_color =
                settings_color_to_mpv(SETTINGS.mpv_subtitle_border_color(), (0.0, 0.0, 0.0, 1.0));
            let sub_back_color = settings_color_to_mpv(
                SETTINGS.mpv_subtitle_background_color(),
                (0.0, 0.0, 0.0, 0.0),
            );
            init.set_option("sub-color", sub_color.as_str())?;
            init.set_option("sub-border-color", sub_border_color.as_str())?;
            init.set_option("sub-back-color", sub_back_color.as_str())?;

            // Video aspect, color grading, deband, deinterlace, scaling & dithering
            init.set_option(
                "panscan",
                if SETTINGS.mpv_video_aspect() == 1 {
                    1.0
                } else {
                    0.0
                },
            )?;
            init.set_option("brightness", SETTINGS.mpv_video_brightness() as f64)?;
            init.set_option("contrast", SETTINGS.mpv_video_contrast() as f64)?;
            init.set_option("saturation", SETTINGS.mpv_video_saturation() as f64)?;
            init.set_option("hue", SETTINGS.mpv_video_hue() as f64)?;
            init.set_option("gamma", SETTINGS.mpv_video_gamma() as f64)?;
            init.set_option("deband", SETTINGS.mpv_deband())?;
            init.set_option("deband-iterations", SETTINGS.mpv_deband_iterations() as i64)?;
            init.set_option("deband-threshold", SETTINGS.mpv_deband_threshold() as f64)?;
            init.set_option("deband-range", SETTINGS.mpv_deband_range() as f64)?;
            init.set_option("deband-grain", SETTINGS.mpv_deband_grain() as f64)?;
            init.set_option("deinterlace", SETTINGS.mpv_video_deinterlace())?;
            init.set_option("scale", match_video_upscale(SETTINGS.mpv_video_scale()))?;
            init.set_option(
                "dscale",
                match_video_downscale(SETTINGS.mpv_video_dscale()),
            )?;
            let cscale = match_video_cscale(SETTINGS.mpv_video_cscale());
            if !cscale.is_empty() {
                init.set_option("cscale", cscale)?;
            }
            init.set_option("correct-downscaling", SETTINGS.mpv_correct_downscaling())?;
            init.set_option("sigmoid-upscaling", SETTINGS.mpv_sigmoid_upscaling())?;
            init.set_option("scale-antiring", SETTINGS.mpv_scale_antiring())?;
            init.set_option("sharpen", SETTINGS.mpv_video_sharpen())?;
            init.set_option("dither", match_dither(SETTINGS.mpv_dither()))?;
            init.set_option("temporal-dither", SETTINGS.mpv_temporal_dither())?;

            // HDR & tone mapping
            init.set_option(
                "tone-mapping",
                match_tone_mapping(SETTINGS.mpv_tone_mapping()),
            )?;
            let target_peak = match_target_peak(SETTINGS.mpv_target_peak());
            init.set_option("target-peak", target_peak.as_str())?;
            init.set_option(
                "hdr-compute-peak",
                match_hdr_compute_peak(SETTINGS.mpv_hdr_compute_peak()),
            )?;
            init.set_option(
                "hdr-contrast-recovery",
                SETTINGS.mpv_hdr_contrast_recovery(),
            )?;
            init.set_option(
                "inverse-tone-mapping",
                SETTINGS.mpv_inverse_tone_mapping(),
            )?;

            // Video sync, frame interpolation & motion estimation (best-effort for newer mpv options)
            init.set_option("video-sync", match_video_sync(SETTINGS.mpv_video_sync()))?;
            let interp_mode = SETTINGS.mpv_interpolation();
            let interp_str = match_interpolation(interp_mode);
            if let Err(e) = init.set_option("interpolation", interp_str) {
                if interp_mode == 2 {
                    tracing::warn!(
                        "mpv does not support interpolation=motion ({e}); falling back to interpolation=yes"
                    );
                    set_optional("interpolation", "yes");
                } else {
                    tracing::debug!(
                        "Skipping unsupported mpv option interpolation={interp_str}: {e}"
                    );
                }
            }
            init.set_option("tscale", match_tscale(SETTINGS.mpv_tscale()))?;
            init.set_option(
                "interpolation-threshold",
                SETTINGS.mpv_interpolation_threshold(),
            )?;
            init.set_option(
                "interpolation-preserve",
                SETTINGS.mpv_interpolation_preserve(),
            )?;
            set_optional(
                "motion-algo",
                match_motion_algo(SETTINGS.mpv_motion_algo()),
            );
            set_optional(
                "motion-visualize",
                match_motion_visualize(SETTINGS.mpv_motion_visualize()),
            );
            if SETTINGS.mpv_motion_bicubic() {
                set_optional("libplacebo-opts-add", "frame_interp_bicubic=yes");
            }
            set_optional("motion-scale", &format!("{:.2}", SETTINGS.mpv_motion_scale()));
            set_optional(
                "motion-strength",
                &format!("{:.2}", SETTINGS.mpv_motion_strength()),
            );
            set_optional(
                "motion-trace-steps",
                &SETTINGS.mpv_motion_trace_steps().to_string(),
            );
            set_optional(
                "motion-inpaint-threshold",
                &format!("{:.2}", SETTINGS.mpv_motion_inpaint_threshold()),
            );
            set_optional(
                "motion-quality-radius",
                &format!("{:.4}", SETTINGS.mpv_motion_quality_radius()),
            );
            let coarse_block = (SETTINGS.mpv_motion_block_size_coarse() / 2 * 2).clamp(2, 64);
            set_optional("motion-block-size-coarse", &coarse_block.to_string());
            let fine_block = SETTINGS.mpv_motion_block_size_fine().clamp(1, 64);
            set_optional("motion-block-size-fine", &fine_block.to_string());
            let pyramid_levels = match_motion_pyramid_levels(SETTINGS.mpv_motion_pyramid_levels());
            set_optional("motion-pyramid-levels", pyramid_levels.as_str());
            set_optional(
                "motion-search-radius-coarse",
                &SETTINGS.mpv_motion_search_radius_coarse().to_string(),
            );
            set_optional(
                "motion-search-radius-fine",
                &SETTINGS.mpv_motion_search_radius_fine().to_string(),
            );

            // Audio & playback end action
            init.set_option(
                "loop-file",
                if SETTINGS.mpv_action_after_video_end() == 1 {
                    "inf"
                } else {
                    "no"
                },
            )?;
            init.set_option("audio-delay", SETTINGS.mpv_audio_delay() as f64 / 1000.0)?;
            init.set_option(
                "audio-pitch-correction",
                SETTINGS.mpv_audio_pitch_correction(),
            )?;
            init.set_option(
                "audio-normalize-downmix",
                SETTINGS.mpv_audio_normalize_downmix(),
            )?;
            let audio_channel_idx = SETTINGS.mpv_audio_channel();
            if audio_channel_idx == 4 {
                init.set_option("af", "pan=[stereo|c0=c1|c1=c0]")?;
            } else {
                init.set_option("audio-channels", match_audio_channels(audio_channel_idx))?;
            }

            if let Some(uri) = crate::client::proxy::get_proxy_settings() {
                let url = if Url::parse(&uri).is_ok() {
                    uri
                } else {
                    format!("http://{uri}")
                };
                init.set_option("http-proxy", url.as_str())?;
            }

            init.set_option(
                "alang",
                match SETTINGS.mpv_audio_preferred_lang() {
                    0 => "",
                    1 => "eng",
                    2 => "chs",
                    3 => "jpn",
                    4 => "chi",
                    5 => "ara",
                    6 => "nob",
                    7 => "por",
                    8 => "fre",
                    9 => "rus",
                    _ => "",
                },
            )?;

            Ok(())
        })
        .expect("Failed to set mpv initializer");
    }

    fn settings_color_to_mpv(value: String, default: (f32, f32, f32, f32)) -> String {
        let rgba = RGBA::parse(&value)
            .unwrap_or_else(|_| RGBA::new(default.0, default.1, default.2, default.3));

        format!(
            "{}/{}/{}/{}",
            rgba.red(),
            rgba.green(),
            rgba.blue(),
            rgba.alpha()
        )
    }

    fn readable_foreground_color(color: &str) -> &'static str {
        let Ok(color) = color.parse::<RGBA>() else {
            return "#000000";
        };

        // Calculate WCAG relative luminance from sRGB channels.
        let srgb_to_linear = |channel: f32| {
            if channel <= 0.04045 {
                channel / 12.92
            } else {
                ((channel + 0.055) / 1.055).powf(2.4)
            }
        };

        let luminance = 0.2126 * srgb_to_linear(color.red())
            + 0.7152 * srgb_to_linear(color.green())
            + 0.0722 * srgb_to_linear(color.blue());

        // 0.179 is the contrast crossover where black becomes more readable than white.
        if luminance >= 0.179 {
            "#000000"
        } else {
            "#ffffff"
        }
    }
}

glib::wrapper! {
    pub struct TsukimiApplication(ObjectSubclass<imp::TsukimiApplication>)
        @extends gtk::gio::Application, gtk::Application, adw::Application, @implements gtk::gio::ActionGroup, gtk::gio::ActionMap;
}

impl Default for TsukimiApplication {
    fn default() -> Self {
        Self::new()
    }
}

impl TsukimiApplication {
    pub fn new() -> Self {
        glib::Object::new()
    }
}

#[cfg(any(target_os = "windows", test))]
pub(crate) const UI_FONT_SIZE_MIN: i32 = 8;
#[cfg(any(target_os = "windows", test))]
pub(crate) const UI_FONT_SIZE_MAX: i32 = 24;
#[cfg(any(target_os = "windows", test))]
const DEFAULT_FALLBACK_FONT_PT: i32 = 11;

#[cfg(target_os = "windows")]
static DEFAULT_UI_FONT_NAME: std::sync::OnceLock<String> = std::sync::OnceLock::new();

#[cfg(target_os = "windows")]
fn default_ui_font_name(settings: &gtk::Settings) -> &'static str {
    DEFAULT_UI_FONT_NAME
        .get_or_init(|| {
            if let Some(family) = crate::platform::windows::bundled_ui_font_family() {
                return format!("{family} {DEFAULT_FALLBACK_FONT_PT}");
            }
            let base = settings
                .gtk_font_name()
                .map(|name| name.to_string())
                .filter(|name| !name.trim().is_empty())
                .unwrap_or_else(|| format!("Sans {DEFAULT_FALLBACK_FONT_PT}"));
            font_name_with_size(&base, DEFAULT_FALLBACK_FONT_PT)
        })
        .as_str()
}

#[cfg(target_os = "windows")]
pub(crate) fn default_ui_font_size_pt() -> i32 {
    if let Some(name) = DEFAULT_UI_FONT_NAME.get() {
        return font_size_pt_from_name(name);
    }
    gtk::Settings::default()
        .map(|settings| font_size_pt_from_name(default_ui_font_name(&settings)))
        .unwrap_or(DEFAULT_FALLBACK_FONT_PT)
}

#[cfg(any(target_os = "windows", test))]
fn font_name_with_size(base_font_name: &str, size_pt: i32) -> String {
    let mut desc = gtk::pango::FontDescription::from_string(base_font_name);
    if desc.family().is_none() {
        desc.set_family("Sans");
    }
    desc.set_size(size_pt.clamp(UI_FONT_SIZE_MIN, UI_FONT_SIZE_MAX) * gtk::pango::SCALE);
    desc.to_string()
}

#[cfg(any(target_os = "windows", test))]
fn font_size_pt_from_name(font_name: &str) -> i32 {
    let desc = gtk::pango::FontDescription::from_string(font_name);
    let size = desc.size();
    if size > 0 && !desc.is_size_absolute() {
        ((size as f64) / (gtk::pango::SCALE as f64))
            .round()
            .clamp(UI_FONT_SIZE_MIN as f64, UI_FONT_SIZE_MAX as f64) as i32
    } else {
        DEFAULT_FALLBACK_FONT_PT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_font_size_preserves_family_and_clamps() {
        assert_eq!(font_name_with_size("Segoe UI 9", 11), "Segoe UI 11");
        assert_eq!(
            font_name_with_size("LXGW WenKai Screen 11", 13),
            "LXGW WenKai Screen 13"
        );
        assert_eq!(font_name_with_size("Segoe UI 9", 4), "Segoe UI 8");
        assert_eq!(font_name_with_size("Segoe UI 9", 40), "Segoe UI 24");
        assert_eq!(font_size_pt_from_name("LXGW WenKai Screen 11"), 11);
        assert_eq!(font_size_pt_from_name("Sans"), DEFAULT_FALLBACK_FONT_PT);
    }
}
