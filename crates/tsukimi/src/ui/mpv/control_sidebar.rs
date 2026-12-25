use adw::{
    prelude::*,
    subclass::prelude::*,
};
use gettextrs::gettext;
use gtk::{
    CompositeTemplate,
    gio,
    glib,
    template_callbacks,
};

use super::options_matcher::{
    match_audio_channels,
    match_dither,
    match_hdr_compute_peak,
    match_hwdec_interop,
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
};
use crate::ui::{
    GlobalToast,
    models::SETTINGS,
};

mod imp {
    use glib::subclass::InitializingObject;
    use gtk::glib;

    use super::*;
    use crate::ui::mpv::sink::MPVPlaySink;

    #[derive(Debug, Default, CompositeTemplate, glib::Properties)]
    #[template(resource = "/moe/tsuna/tsukimi/ui/mpv_control_sidebar.ui")]
    #[properties(wrapper_type = super::MPVControlSidebar)]
    pub struct MPVControlSidebar {
        #[property(get, set = Self::set_player, explicit_notify, nullable)]
        pub player: glib::WeakRef<MPVPlaySink>,

        #[template_child]
        pub playback_speed_adj: TemplateChild<gtk::Adjustment>,
        #[template_child]
        pub seek_forward_adj: TemplateChild<gtk::Adjustment>,
        #[template_child]
        pub seek_backward_adj: TemplateChild<gtk::Adjustment>,

        #[template_child]
        pub buffer_switchrow: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub cache_size_adj: TemplateChild<gtk::Adjustment>,
        #[template_child]
        pub cache_time_adj: TemplateChild<gtk::Adjustment>,

        #[template_child]
        pub panscan_combo: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub brightness_adj: TemplateChild<gtk::Adjustment>,
        #[template_child]
        pub contrast_adj: TemplateChild<gtk::Adjustment>,
        #[template_child]
        pub gamma_adj: TemplateChild<gtk::Adjustment>,
        #[template_child]
        pub hue_adj: TemplateChild<gtk::Adjustment>,
        #[template_child]
        pub saturation_adj: TemplateChild<gtk::Adjustment>,

        #[template_child]
        pub sub_bold_toggle: TemplateChild<gtk::ToggleButton>,
        #[template_child]
        pub sub_italic_toggle: TemplateChild<gtk::ToggleButton>,
        #[template_child]
        pub sub_position_adj: TemplateChild<gtk::Adjustment>,
        #[template_child]
        pub sub_size_adj: TemplateChild<gtk::Adjustment>,
        #[template_child]
        pub sub_scale_adj: TemplateChild<gtk::Adjustment>,
        #[template_child]
        pub sub_font_button: TemplateChild<gtk::FontDialogButton>,
        #[template_child]
        pub sub_border_style_combo: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub sub_border_size_adj: TemplateChild<gtk::Adjustment>,
        #[template_child]
        pub sub_shadow_offset_adj: TemplateChild<gtk::Adjustment>,
        #[template_child]
        pub stretch_image_subs_to_screen_switchrow: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub sub_ass_override_combo: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub sub_use_margins_switchrow: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub sub_ass_force_margins_switchrow: TemplateChild<adw::SwitchRow>,

        #[template_child]
        pub sub_text_color: TemplateChild<gtk::ColorDialogButton>,
        #[template_child]
        pub sub_border_color: TemplateChild<gtk::ColorDialogButton>,
        #[template_child]
        pub sub_background_color: TemplateChild<gtk::ColorDialogButton>,

        #[template_child]
        pub sub_offset_adj: TemplateChild<gtk::Adjustment>,
        #[template_child]
        pub sub_speed_adj: TemplateChild<gtk::Adjustment>,

        #[template_child]
        pub audio_offset_adj: TemplateChild<gtk::Adjustment>,
        #[template_child]
        pub audio_channel_combo: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub audio_pitch_correction_switchrow: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub audio_normalize_downmix_switchrow: TemplateChild<adw::SwitchRow>,

        #[template_child]
        pub deband_switch: TemplateChild<gtk::Switch>,
        #[template_child]
        pub deband_iterations_adj: TemplateChild<gtk::Adjustment>,
        #[template_child]
        pub deband_threshold_adj: TemplateChild<gtk::Adjustment>,
        #[template_child]
        pub deband_range_adj: TemplateChild<gtk::Adjustment>,
        #[template_child]
        pub deband_grain_adj: TemplateChild<gtk::Adjustment>,

        #[template_child]
        pub video_deinterlace_switchrow: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub video_upsacle_filter_combo: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub video_downscale_filter_combo: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub video_cscale_filter_combo: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub correct_downscaling_switchrow: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub sigmoid_upscaling_switchrow: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub scale_antiring_adj: TemplateChild<gtk::Adjustment>,
        #[template_child]
        pub video_sharpen_adj: TemplateChild<gtk::Adjustment>,
        #[template_child]
        pub dither_combo: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub temporal_dither_switchrow: TemplateChild<adw::SwitchRow>,

        #[template_child]
        pub tone_mapping_combo: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub target_peak_adj: TemplateChild<gtk::Adjustment>,
        #[template_child]
        pub hdr_compute_peak_combo: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub hdr_contrast_recovery_adj: TemplateChild<gtk::Adjustment>,
        #[template_child]
        pub inverse_tone_mapping_switchrow: TemplateChild<adw::SwitchRow>,

        #[template_child]
        pub video_sync_combo: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub interpolation_combo: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub tscale_combo: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub interpolation_threshold_adj: TemplateChild<gtk::Adjustment>,
        #[template_child]
        pub interpolation_preserve_switchrow: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub motion_expander: TemplateChild<adw::ExpanderRow>,
        #[template_child]
        pub motion_algo_combo: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub motion_visualize_combo: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub motion_bicubic_switchrow: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub motion_scale_adj: TemplateChild<gtk::Adjustment>,
        #[template_child]
        pub motion_strength_adj: TemplateChild<gtk::Adjustment>,
        #[template_child]
        pub motion_trace_steps_adj: TemplateChild<gtk::Adjustment>,
        #[template_child]
        pub motion_inpaint_threshold_adj: TemplateChild<gtk::Adjustment>,
        #[template_child]
        pub motion_quality_radius_adj: TemplateChild<gtk::Adjustment>,
        #[template_child]
        pub motion_block_size_coarse_adj: TemplateChild<gtk::Adjustment>,
        #[template_child]
        pub motion_block_size_fine_adj: TemplateChild<gtk::Adjustment>,
        #[template_child]
        pub motion_pyramid_levels_adj: TemplateChild<gtk::Adjustment>,
        #[template_child]
        pub motion_search_radius_coarse_adj: TemplateChild<gtk::Adjustment>,
        #[template_child]
        pub motion_search_radius_fine_adj: TemplateChild<gtk::Adjustment>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for MPVControlSidebar {
        const NAME: &'static str = "MPVControlSidebar";
        type Type = super::MPVControlSidebar;
        type ParentType = adw::NavigationPage;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.bind_template_instance_callbacks();
        }

        fn instance_init(obj: &InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[glib::derived_properties]
    impl ObjectImpl for MPVControlSidebar {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().bind_actions();
        }
    }

    impl WidgetImpl for MPVControlSidebar {}
    impl NavigationPageImpl for MPVControlSidebar {}

    impl MPVControlSidebar {
        fn set_player(&self, player: Option<MPVPlaySink>) {
            if self.player.upgrade() == player {
                return;
            }
            self.player.set(player.as_ref());
        }
    }
}

glib::wrapper! {
    pub struct MPVControlSidebar(ObjectSubclass<imp::MPVControlSidebar>)
        @extends gtk::Widget, gtk::ListBoxRow, adw::NavigationPage, @implements gtk::Accessible , gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for MPVControlSidebar {
    fn default() -> Self {
        Self::new()
    }
}

#[template_callbacks]
impl MPVControlSidebar {
    pub fn new() -> Self {
        glib::Object::new()
    }

    pub fn bind_actions(&self) {
        let action_group = gio::SimpleActionGroup::new();

        let action_text = gio::ActionEntry::builder("text-justify")
            .parameter_type(Some(&i32::static_variant_type()))
            .state(SETTINGS.mpv_subtitle_justify().to_variant())
            .activate(glib::clone!(
                #[weak(rename_to = obj)]
                self,
                move |_, action, parameter| {
                    let parameter = parameter
                        .expect("Could not get parameter.")
                        .get::<i32>()
                        .expect("The variant needs to be of type `i32`.");

                    match parameter {
                        0 => obj.set_mpv_property("sub-justify", "left"),
                        1 => obj.set_mpv_property("sub-justify", "center"),
                        2 => obj.set_mpv_property("sub-justify", "right"),
                        _ => {}
                    }
                    SETTINGS.set_int("mpv-subtitle-justify", parameter).unwrap();
                    action.set_state(&parameter.to_variant());
                }
            ))
            .build();

        let action_video_end = gio::ActionEntry::builder("video-end")
            .parameter_type(Some(&i32::static_variant_type()))
            .state(SETTINGS.mpv_action_after_video_end().to_variant())
            .activate(glib::clone!(
                #[weak(rename_to = obj)]
                self,
                move |_, action, parameter| {
                    let parameter = parameter
                        .expect("Could not get parameter.")
                        .get::<i32>()
                        .expect("The variant needs to be of type `i32`.");

                    obj.set_mpv_property("loop-file", if parameter == 1 { "inf" } else { "no" });
                    SETTINGS.set_mpv_action_after_video_end(parameter).unwrap();
                    action.set_state(&parameter.to_variant());
                }
            ))
            .build();

        let action_hwdec = gio::ActionEntry::builder("hwdec")
            .parameter_type(Some(&i32::static_variant_type()))
            .state(SETTINGS.mpv_hwdec().to_variant())
            .activate(glib::clone!(
                #[weak(rename_to = obj)]
                self,
                move |_, action, parameter| {
                    let parameter = parameter
                        .expect("Could not get parameter.")
                        .get::<i32>()
                        .expect("The variant needs to be of type `i32`.");

                    let option = match_hwdec_interop(parameter);
                    obj.set_mpv_property("hwdec", option);

                    SETTINGS.set_mpv_hwdec(parameter).unwrap();
                    action.set_state(&parameter.to_variant());
                }
            ))
            .build();

        action_group.add_action_entries([action_text, action_video_end, action_hwdec]);
        self.insert_action_group("mpv", Some(&action_group));

        let imp = self.imp();

        // Playback & seek
        SETTINGS
            .bind("mpv-playback-speed", &imp.playback_speed_adj.get(), "value")
            .build();
        SETTINGS
            .bind(
                "mpv-seek-backward-step",
                &imp.seek_backward_adj.get(),
                "value",
            )
            .build();
        SETTINGS
            .bind(
                "mpv-seek-forward-step",
                &imp.seek_forward_adj.get(),
                "value",
            )
            .build();

        // Cache
        SETTINGS
            .bind(
                "mpv-show-buffer-speed",
                &imp.buffer_switchrow.get(),
                "active",
            )
            .build();
        SETTINGS
            .bind("mpv-cache-size", &imp.cache_size_adj.get(), "value")
            .build();
        SETTINGS
            .bind("mpv-cache-time", &imp.cache_time_adj.get(), "value")
            .build();

        // Subtitles
        imp.sub_font_button
            .set_font_desc(&gtk::pango::FontDescription::from_string(
                &SETTINGS.mpv_subtitle_font(),
            ));
        imp.sub_text_color.set_rgba(&rgba_from_settings(
            SETTINGS.mpv_subtitle_text_color(),
            gtk::gdk::RGBA::new(1.0, 1.0, 1.0, 1.0),
        ));
        imp.sub_border_color.set_rgba(&rgba_from_settings(
            SETTINGS.mpv_subtitle_border_color(),
            gtk::gdk::RGBA::new(0.0, 0.0, 0.0, 1.0),
        ));
        imp.sub_background_color.set_rgba(&rgba_from_settings(
            SETTINGS.mpv_subtitle_background_color(),
            gtk::gdk::RGBA::new(0.0, 0.0, 0.0, 0.0),
        ));
        SETTINGS
            .bind("mpv-subtitle-bold", &imp.sub_bold_toggle.get(), "active")
            .build();
        SETTINGS
            .bind(
                "mpv-subtitle-italic",
                &imp.sub_italic_toggle.get(),
                "active",
            )
            .build();
        SETTINGS
            .bind(
                "mpv-subtitle-position",
                &imp.sub_position_adj.get(),
                "value",
            )
            .build();
        SETTINGS
            .bind("mpv-subtitle-size", &imp.sub_size_adj.get(), "value")
            .build();
        SETTINGS
            .bind("mpv-subtitle-scale", &imp.sub_scale_adj.get(), "value")
            .build();
        SETTINGS
            .bind(
                "mpv-subtitle-border-style",
                &imp.sub_border_style_combo.get(),
                "selected",
            )
            .build();
        SETTINGS
            .bind(
                "mpv-subtitle-border-size",
                &imp.sub_border_size_adj.get(),
                "value",
            )
            .build();
        SETTINGS
            .bind(
                "mpv-subtitle-shadow-offset",
                &imp.sub_shadow_offset_adj.get(),
                "value",
            )
            .build();
        SETTINGS
            .bind(
                "mpv-subtitle-stretch-image-subs-to-screen",
                &imp.stretch_image_subs_to_screen_switchrow.get(),
                "active",
            )
            .build();
        SETTINGS
            .bind(
                "mpv-subtitle-ass-override",
                &imp.sub_ass_override_combo.get(),
                "selected",
            )
            .build();
        SETTINGS
            .bind(
                "mpv-subtitle-use-margins",
                &imp.sub_use_margins_switchrow.get(),
                "active",
            )
            .build();
        SETTINGS
            .bind(
                "mpv-subtitle-ass-force-margins",
                &imp.sub_ass_force_margins_switchrow.get(),
                "active",
            )
            .build();
        SETTINGS
            .bind("mpv-subtitle-delay", &imp.sub_offset_adj.get(), "value")
            .build();
        SETTINGS
            .bind("mpv-subtitle-speed", &imp.sub_speed_adj.get(), "value")
            .build();

        // Audio
        SETTINGS
            .bind("mpv-audio-delay", &imp.audio_offset_adj.get(), "value")
            .build();
        SETTINGS
            .bind(
                "mpv-audio-channel",
                &imp.audio_channel_combo.get(),
                "selected",
            )
            .build();
        SETTINGS
            .bind(
                "mpv-audio-pitch-correction",
                &imp.audio_pitch_correction_switchrow.get(),
                "active",
            )
            .build();
        SETTINGS
            .bind(
                "mpv-audio-normalize-downmix",
                &imp.audio_normalize_downmix_switchrow.get(),
                "active",
            )
            .build();

        // Video
        SETTINGS
            .bind("mpv-video-aspect", &imp.panscan_combo.get(), "selected")
            .build();
        SETTINGS
            .bind("mpv-video-brightness", &imp.brightness_adj.get(), "value")
            .build();
        SETTINGS
            .bind("mpv-video-contrast", &imp.contrast_adj.get(), "value")
            .build();
        SETTINGS
            .bind("mpv-video-saturation", &imp.saturation_adj.get(), "value")
            .build();
        SETTINGS
            .bind("mpv-video-hue", &imp.hue_adj.get(), "value")
            .build();
        SETTINGS
            .bind("mpv-video-gamma", &imp.gamma_adj.get(), "value")
            .build();
        SETTINGS
            .bind("mpv-deband", &imp.deband_switch.get(), "active")
            .build();
        SETTINGS
            .bind(
                "mpv-deband-iterations",
                &imp.deband_iterations_adj.get(),
                "value",
            )
            .build();
        SETTINGS
            .bind(
                "mpv-deband-threshold",
                &imp.deband_threshold_adj.get(),
                "value",
            )
            .build();
        SETTINGS
            .bind("mpv-deband-range", &imp.deband_range_adj.get(), "value")
            .build();
        SETTINGS
            .bind("mpv-deband-grain", &imp.deband_grain_adj.get(), "value")
            .build();
        SETTINGS
            .bind(
                "mpv-video-deinterlace",
                &imp.video_deinterlace_switchrow.get(),
                "active",
            )
            .build();
        SETTINGS
            .bind(
                "mpv-video-scale",
                &imp.video_upsacle_filter_combo.get(),
                "selected",
            )
            .build();
        SETTINGS
            .bind(
                "mpv-video-dscale",
                &imp.video_downscale_filter_combo.get(),
                "selected",
            )
            .build();
        SETTINGS
            .bind(
                "mpv-video-cscale",
                &imp.video_cscale_filter_combo.get(),
                "selected",
            )
            .build();
        SETTINGS
            .bind(
                "mpv-correct-downscaling",
                &imp.correct_downscaling_switchrow.get(),
                "active",
            )
            .build();
        SETTINGS
            .bind(
                "mpv-sigmoid-upscaling",
                &imp.sigmoid_upscaling_switchrow.get(),
                "active",
            )
            .build();
        SETTINGS
            .bind("mpv-scale-antiring", &imp.scale_antiring_adj.get(), "value")
            .build();
        SETTINGS
            .bind("mpv-video-sharpen", &imp.video_sharpen_adj.get(), "value")
            .build();
        SETTINGS
            .bind("mpv-dither", &imp.dither_combo.get(), "selected")
            .build();
        SETTINGS
            .bind(
                "mpv-temporal-dither",
                &imp.temporal_dither_switchrow.get(),
                "active",
            )
            .build();

        // HDR & tone mapping
        SETTINGS
            .bind(
                "mpv-tone-mapping",
                &imp.tone_mapping_combo.get(),
                "selected",
            )
            .build();
        SETTINGS
            .bind("mpv-target-peak", &imp.target_peak_adj.get(), "value")
            .build();
        SETTINGS
            .bind(
                "mpv-hdr-compute-peak",
                &imp.hdr_compute_peak_combo.get(),
                "selected",
            )
            .build();
        SETTINGS
            .bind(
                "mpv-hdr-contrast-recovery",
                &imp.hdr_contrast_recovery_adj.get(),
                "value",
            )
            .build();
        SETTINGS
            .bind(
                "mpv-inverse-tone-mapping",
                &imp.inverse_tone_mapping_switchrow.get(),
                "active",
            )
            .build();

        // Frame sync & interpolation
        SETTINGS
            .bind("mpv-video-sync", &imp.video_sync_combo.get(), "selected")
            .build();
        SETTINGS
            .bind(
                "mpv-interpolation",
                &imp.interpolation_combo.get(),
                "selected",
            )
            .build();
        SETTINGS
            .bind("mpv-tscale", &imp.tscale_combo.get(), "selected")
            .build();
        SETTINGS
            .bind(
                "mpv-interpolation-threshold",
                &imp.interpolation_threshold_adj.get(),
                "value",
            )
            .build();
        SETTINGS
            .bind(
                "mpv-interpolation-preserve",
                &imp.interpolation_preserve_switchrow.get(),
                "active",
            )
            .build();
        SETTINGS
            .bind("mpv-motion-algo", &imp.motion_algo_combo.get(), "selected")
            .build();
        SETTINGS
            .bind(
                "mpv-motion-visualize",
                &imp.motion_visualize_combo.get(),
                "selected",
            )
            .build();
        SETTINGS
            .bind(
                "mpv-motion-bicubic",
                &imp.motion_bicubic_switchrow.get(),
                "active",
            )
            .build();
        SETTINGS
            .bind("mpv-motion-scale", &imp.motion_scale_adj.get(), "value")
            .build();
        SETTINGS
            .bind(
                "mpv-motion-strength",
                &imp.motion_strength_adj.get(),
                "value",
            )
            .build();
        SETTINGS
            .bind(
                "mpv-motion-trace-steps",
                &imp.motion_trace_steps_adj.get(),
                "value",
            )
            .build();
        SETTINGS
            .bind(
                "mpv-motion-inpaint-threshold",
                &imp.motion_inpaint_threshold_adj.get(),
                "value",
            )
            .build();
        SETTINGS
            .bind(
                "mpv-motion-quality-radius",
                &imp.motion_quality_radius_adj.get(),
                "value",
            )
            .build();
        SETTINGS
            .bind(
                "mpv-motion-block-size-coarse",
                &imp.motion_block_size_coarse_adj.get(),
                "value",
            )
            .build();
        SETTINGS
            .bind(
                "mpv-motion-block-size-fine",
                &imp.motion_block_size_fine_adj.get(),
                "value",
            )
            .build();
        SETTINGS
            .bind(
                "mpv-motion-pyramid-levels",
                &imp.motion_pyramid_levels_adj.get(),
                "value",
            )
            .build();
        SETTINGS
            .bind(
                "mpv-motion-search-radius-coarse",
                &imp.motion_search_radius_coarse_adj.get(),
                "value",
            )
            .build();
        SETTINGS
            .bind(
                "mpv-motion-search-radius-fine",
                &imp.motion_search_radius_fine_adj.get(),
                "value",
            )
            .build();

        imp.motion_expander
            .set_expanded(imp.interpolation_combo.selected() == 2);
        imp.motion_visualize_combo
            .set_sensitive(imp.motion_algo_combo.selected() == 1);
    }

    pub fn set_mpv_property<V>(&self, property: &str, value: V)
    where
        V: Into<mutsumi::MpvValue>,
    {
        if let Some(player) = self.player() {
            player.set_property(property, value)
        }
    }

    fn set_libplacebo_opt(&self, key: &str, value: Option<&str>) {
        if let Some(player) = self.player() {
            match value {
                Some(val) => {
                    let entry = format!("{key}={val}");
                    player
                        .mpv()
                        .mpv
                        .command("change-list", &["libplacebo-opts", "add", entry.as_str()]);
                }
                None => {
                    player
                        .mpv()
                        .mpv
                        .command("change-list", &["libplacebo-opts", "remove", key]);
                }
            }
        }
    }

    pub fn set_playback_speed(&self, value: f64) {
        let adj = &self.imp().playback_speed_adj;
        if (adj.value() - value).abs() > f64::EPSILON {
            adj.set_value(value);
        }
    }

    #[template_callback]
    pub fn on_playback_speed(&self, _param: glib::ParamSpec, spin: adw::SpinRow) {
        if let Some(player) = self.player() {
            player.set_speed(spin.value());
        }
    }

    #[template_callback]
    pub fn on_brightness_spinrow(&self, _param: glib::ParamSpec, spin: adw::SpinRow) {
        self.set_mpv_property("brightness", spin.value());
    }

    #[template_callback]
    pub fn on_contrast_spinrow(&self, _param: glib::ParamSpec, spin: adw::SpinRow) {
        self.set_mpv_property("contrast", spin.value());
    }

    #[template_callback]
    pub fn on_gamma_spinrow(&self, _param: glib::ParamSpec, spin: adw::SpinRow) {
        self.set_mpv_property("gamma", spin.value());
    }

    #[template_callback]
    pub fn on_hue_spinrow(&self, _param: glib::ParamSpec, spin: adw::SpinRow) {
        self.set_mpv_property("hue", spin.value());
    }

    #[template_callback]
    pub fn on_saturation_spinrow(&self, _param: glib::ParamSpec, spin: adw::SpinRow) {
        self.set_mpv_property("saturation", spin.value());
    }

    #[template_callback]
    pub fn on_sub_position(&self, _param: glib::ParamSpec, spin: adw::SpinRow) {
        self.set_mpv_property("sub-pos", spin.value());
    }

    #[template_callback]
    pub fn on_sub_size(&self, _param: glib::ParamSpec, spin: adw::SpinRow) {
        self.set_mpv_property("sub-font-size", spin.value());
    }

    #[template_callback]
    pub fn on_sub_scale(&self, _param: glib::ParamSpec, spin: adw::SpinRow) {
        self.set_mpv_property("sub-scale", spin.value());
    }

    #[template_callback]
    pub fn on_sub_speed(&self, _param: glib::ParamSpec, spin: adw::SpinRow) {
        self.set_mpv_property("sub-speed", spin.value());
    }

    #[template_callback]
    pub fn on_cache_size(&self, _param: glib::ParamSpec, spin: adw::SpinRow) {
        self.set_mpv_property("demuxer-max-bytes", format!("{}MiB", spin.value()));
    }

    #[template_callback]
    pub fn on_cache_time(&self, _param: glib::ParamSpec, spin: adw::SpinRow) {
        self.set_mpv_property("cache-secs", spin.value());
    }

    #[template_callback]
    pub fn on_border_size(&self, _param: glib::ParamSpec, spin: adw::SpinRow) {
        self.set_mpv_property("sub-border-size", spin.value());
    }

    #[template_callback]
    fn on_video_deband(&self, _param: glib::ParamSpec, switch: gtk::Switch) {
        self.set_mpv_property("deband", switch.is_active());
    }

    #[template_callback]
    pub fn on_sub_bold(&self, button: gtk::ToggleButton) {
        self.set_mpv_property("sub-bold", button.is_active());
    }

    #[template_callback]
    pub fn on_sub_italic(&self, button: gtk::ToggleButton) {
        self.set_mpv_property("sub-italic", button.is_active());
    }

    #[template_callback]
    pub fn on_stretch_image_subs_to_screen(&self, _param: glib::ParamSpec, switch: adw::SwitchRow) {
        self.set_mpv_property("stretch-image-subs-to-screen", switch.is_active());
    }

    #[template_callback]
    fn on_sub_ass_override(&self, _param: glib::ParamSpec, combo: adw::ComboRow) {
        let mode = match_sub_ass_override(combo.selected() as i32);
        self.set_mpv_property("sub-ass-override", mode);
    }

    #[template_callback]
    fn on_sub_use_margins(&self, _param: glib::ParamSpec, switch: adw::SwitchRow) {
        self.set_mpv_property("sub-use-margins", switch.is_active());
    }

    #[template_callback]
    fn on_sub_ass_force_margins(&self, _param: glib::ParamSpec, switch: adw::SwitchRow) {
        self.set_mpv_property("sub-ass-force-margins", switch.is_active());
    }

    #[template_callback]
    pub fn on_sub_font(&self, _param: glib::ParamSpec, button: gtk::FontDialogButton) {
        if let Some(font_desc) = button.font_desc() {
            let font = font_desc.to_string();
            let _ = SETTINGS.set_mpv_subtitle_font(font.clone());
            self.set_mpv_property("sub-font", font);
        }
    }

    #[template_callback]
    pub fn on_sub_text_color(&self, _param: glib::ParamSpec, color: gtk::ColorDialogButton) {
        let rgba = color.rgba();
        let _ = SETTINGS.set_mpv_subtitle_text_color(&rgba.to_string());
        self.set_mpv_property(
            "sub-color",
            rgba_to_mpv_color((rgba.red(), rgba.green(), rgba.blue(), rgba.alpha())),
        );
    }

    #[template_callback]
    pub fn on_sub_border_color(&self, _param: glib::ParamSpec, color: gtk::ColorDialogButton) {
        let rgba = color.rgba();
        let _ = SETTINGS.set_mpv_subtitle_border_color(&rgba.to_string());
        self.set_mpv_property(
            "sub-border-color",
            rgba_to_mpv_color((rgba.red(), rgba.green(), rgba.blue(), rgba.alpha())),
        );
    }

    #[template_callback]
    pub fn on_sub_background_color(&self, _param: glib::ParamSpec, color: gtk::ColorDialogButton) {
        let rgba = color.rgba();
        let _ = SETTINGS.set_mpv_subtitle_background_color(&rgba.to_string());
        self.set_mpv_property(
            "sub-back-color",
            rgba_to_mpv_color((rgba.red(), rgba.green(), rgba.blue(), rgba.alpha())),
        );
    }

    #[template_callback]
    pub fn on_shadow_offset(&self, _param: glib::ParamSpec, spin: adw::SpinRow) {
        self.set_mpv_property("sub-shadow-offset", spin.value());
    }

    #[template_callback]
    pub fn on_sub_offset(&self, _param: glib::ParamSpec, spin: adw::SpinRow) {
        self.set_mpv_property("sub-delay", spin.value() / 1000.0);
    }

    #[template_callback]
    pub fn on_border_style(&self, _param: glib::ParamSpec, combo: adw::ComboRow) {
        let border_style = match_sub_border_style(combo.selected() as i32);
        self.set_mpv_property("sub-border-style", border_style);
    }

    #[template_callback]
    fn on_video_filter_clear(&self, _button: gtk::Button) {
        let imp = self.imp();
        imp.brightness_adj.set_value(0.0);
        imp.contrast_adj.set_value(0.0);
        imp.gamma_adj.set_value(0.0);
        imp.hue_adj.set_value(0.0);
        imp.saturation_adj.set_value(0.0);

        self.toast(gettext("Video filter settings cleared."));
    }

    #[template_callback]
    fn on_video_deinterlace(&self, _param: glib::ParamSpec, switch: adw::SwitchRow) {
        self.set_mpv_property("deinterlace", switch.is_active());
    }

    #[template_callback]
    fn on_sub_clear(&self, _button: gtk::Button) {
        let imp = self.imp();
        imp.sub_bold_toggle.set_active(false);
        imp.sub_italic_toggle.set_active(false);
        imp.sub_position_adj.set_value(100.0);
        imp.sub_size_adj.set_value(55.0);
        imp.sub_scale_adj.set_value(1.0);
        imp.sub_font_button
            .set_font_desc(&gtk::pango::FontDescription::from_string(""));
        let _ = self.activate_action("mpv.text-justify", Some(&1.to_variant()));
        imp.sub_border_style_combo.set_selected(0);
        imp.sub_border_size_adj.set_value(3.0);
        imp.sub_shadow_offset_adj.set_value(0.0);
        imp.stretch_image_subs_to_screen_switchrow.set_active(false);
        imp.sub_ass_override_combo.set_selected(0);
        imp.sub_use_margins_switchrow.set_active(true);
        imp.sub_ass_force_margins_switchrow.set_active(false);

        self.toast(gettext("Subtitle settings cleared."));
    }

    #[template_callback]
    fn on_sub_color_clear(&self, _button: gtk::Button) {
        let imp = self.imp();
        imp.sub_text_color
            .set_rgba(&gtk::gdk::RGBA::new(1.0, 1.0, 1.0, 1.0));
        imp.sub_border_color
            .set_rgba(&gtk::gdk::RGBA::new(0.0, 0.0, 0.0, 1.0));
        imp.sub_background_color
            .set_rgba(&gtk::gdk::RGBA::new(0.0, 0.0, 0.0, 0.0));

        self.toast(gettext("Subtitle color settings cleared."));
    }

    #[template_callback]
    fn on_sub_offset_clear(&self, _button: gtk::Button) {
        let imp = self.imp();
        imp.sub_offset_adj.set_value(0.0);
        imp.sub_speed_adj.set_value(1.0);

        self.toast(gettext("Subtitle offset settings cleared."));
    }

    #[template_callback]
    fn on_audio_offset(&self, _param: glib::ParamSpec, spin: adw::SpinRow) {
        self.set_mpv_property("audio-delay", spin.value() / 1000.0);
    }

    #[template_callback]
    fn on_audio_pitch_correction(&self, _param: glib::ParamSpec, switch: adw::SwitchRow) {
        self.set_mpv_property("audio-pitch-correction", switch.is_active());
    }

    #[template_callback]
    fn on_audio_normalize_downmix(&self, _param: glib::ParamSpec, switch: adw::SwitchRow) {
        self.set_mpv_property("audio-normalize-downmix", switch.is_active());
    }

    #[template_callback]
    fn on_deband_iterations_spinrow(&self, _param: glib::ParamSpec, spin: adw::SpinRow) {
        self.set_mpv_property("deband-iterations", spin.value() as i64);
    }

    #[template_callback]
    fn on_deband_threshold_spinrow(&self, _param: glib::ParamSpec, spin: adw::SpinRow) {
        self.set_mpv_property("deband-threshold", spin.value());
    }

    #[template_callback]
    fn on_deband_range_spinrow(&self, _param: glib::ParamSpec, spin: adw::SpinRow) {
        self.set_mpv_property("deband-range", spin.value());
    }

    #[template_callback]
    fn on_deband_grain_spinrow(&self, _param: glib::ParamSpec, spin: adw::SpinRow) {
        self.set_mpv_property("deband-grain", spin.value());
    }

    #[template_callback]
    fn on_video_upscale(&self, _param: glib::ParamSpec, combo: adw::ComboRow) {
        let upscaler = match_video_upscale(combo.selected() as i32);
        self.set_mpv_property("scale", upscaler);
    }

    #[template_callback]
    fn on_video_downscale(&self, _param: glib::ParamSpec, combo: adw::ComboRow) {
        let downscaler = match_video_downscale(combo.selected() as i32);
        self.set_mpv_property("dscale", downscaler);
    }

    #[template_callback]
    fn on_video_cscale(&self, _param: glib::ParamSpec, combo: adw::ComboRow) {
        let cscaler = match_video_cscale(combo.selected() as i32);
        self.set_mpv_property("cscale", cscaler);
    }

    #[template_callback]
    fn on_correct_downscaling(&self, _param: glib::ParamSpec, switch: adw::SwitchRow) {
        self.set_mpv_property("correct-downscaling", switch.is_active());
    }

    #[template_callback]
    fn on_sigmoid_upscaling(&self, _param: glib::ParamSpec, switch: adw::SwitchRow) {
        self.set_mpv_property("sigmoid-upscaling", switch.is_active());
    }

    #[template_callback]
    fn on_scale_antiring(&self, _param: glib::ParamSpec, spin: adw::SpinRow) {
        self.set_mpv_property("scale-antiring", spin.value());
    }

    #[template_callback]
    fn on_video_sharpen(&self, _param: glib::ParamSpec, spin: adw::SpinRow) {
        self.set_mpv_property("sharpen", spin.value());
    }

    #[template_callback]
    fn on_dither(&self, _param: glib::ParamSpec, combo: adw::ComboRow) {
        let dither = match_dither(combo.selected() as i32);
        self.set_mpv_property("dither", dither);
    }

    #[template_callback]
    fn on_temporal_dither(&self, _param: glib::ParamSpec, switch: adw::SwitchRow) {
        self.set_mpv_property("temporal-dither", switch.is_active());
    }

    #[template_callback]
    fn on_video_scaling_clear(&self, _button: gtk::Button) {
        let imp = self.imp();
        imp.video_upsacle_filter_combo.set_selected(0);
        imp.video_downscale_filter_combo.set_selected(0);
        imp.video_cscale_filter_combo.set_selected(0);
        imp.correct_downscaling_switchrow.set_active(true);
        imp.sigmoid_upscaling_switchrow.set_active(true);
        imp.scale_antiring_adj.set_value(0.0);
        imp.video_sharpen_adj.set_value(0.0);
        imp.dither_combo.set_selected(0);
        imp.temporal_dither_switchrow.set_active(false);

        self.toast(gettext("Scaling and dithering settings cleared."));
    }

    #[template_callback]
    fn on_tone_mapping(&self, _param: glib::ParamSpec, combo: adw::ComboRow) {
        let tm = match_tone_mapping(combo.selected() as i32);
        self.set_mpv_property("tone-mapping", tm);
    }

    #[template_callback]
    fn on_target_peak(&self, _param: glib::ParamSpec, spin: adw::SpinRow) {
        let peak = match_target_peak(spin.value().round() as i32);
        self.set_mpv_property("target-peak", peak);
    }

    #[template_callback]
    fn on_hdr_compute_peak(&self, _param: glib::ParamSpec, combo: adw::ComboRow) {
        let mode = match_hdr_compute_peak(combo.selected() as i32);
        self.set_mpv_property("hdr-compute-peak", mode);
    }

    #[template_callback]
    fn on_hdr_contrast_recovery(&self, _param: glib::ParamSpec, spin: adw::SpinRow) {
        self.set_mpv_property("hdr-contrast-recovery", spin.value());
    }

    #[template_callback]
    fn on_inverse_tone_mapping(&self, _param: glib::ParamSpec, switch: adw::SwitchRow) {
        self.set_mpv_property("inverse-tone-mapping", switch.is_active());
    }

    #[template_callback]
    fn on_hdr_clear(&self, _button: gtk::Button) {
        let imp = self.imp();
        imp.tone_mapping_combo.set_selected(0);
        imp.target_peak_adj.set_value(0.0);
        imp.hdr_compute_peak_combo.set_selected(0);
        imp.hdr_contrast_recovery_adj.set_value(0.0);
        imp.inverse_tone_mapping_switchrow.set_active(false);

        self.toast(gettext("HDR tone-mapping settings cleared."));
    }

    #[template_callback]
    fn on_video_sync(&self, _param: glib::ParamSpec, combo: adw::ComboRow) {
        let sync = match_video_sync(combo.selected() as i32);
        self.set_mpv_property("video-sync", sync);
    }

    #[template_callback]
    fn on_interpolation(&self, _param: glib::ParamSpec, combo: adw::ComboRow) {
        let selected = combo.selected() as i32;
        self.imp().motion_expander.set_expanded(selected == 2);
        let mode = match_interpolation(selected);
        self.set_mpv_property("interpolation", mode);
    }

    #[template_callback]
    fn on_tscale(&self, _param: glib::ParamSpec, combo: adw::ComboRow) {
        let tscale = match_tscale(combo.selected() as i32);
        self.set_mpv_property("tscale", tscale);
    }

    #[template_callback]
    fn on_interpolation_threshold(&self, _param: glib::ParamSpec, spin: adw::SpinRow) {
        self.set_mpv_property("interpolation-threshold", spin.value());
    }

    #[template_callback]
    fn on_interpolation_preserve(&self, _param: glib::ParamSpec, switch: adw::SwitchRow) {
        self.set_mpv_property("interpolation-preserve", switch.is_active());
    }

    #[template_callback]
    fn on_motion_algo(&self, _param: glib::ParamSpec, combo: adw::ComboRow) {
        let selected = combo.selected() as i32;
        self.imp()
            .motion_visualize_combo
            .set_sensitive(selected == 1);
        let algo = match_motion_algo(selected);
        self.set_mpv_property("motion-algo", algo);
    }

    #[template_callback]
    fn on_motion_visualize(&self, _param: glib::ParamSpec, combo: adw::ComboRow) {
        let mode = match_motion_visualize(combo.selected() as i32);
        self.set_mpv_property("motion-visualize", mode);
    }

    #[template_callback]
    fn on_motion_bicubic(&self, _param: glib::ParamSpec, switch: adw::SwitchRow) {
        self.set_libplacebo_opt("frame_interp_bicubic", switch.is_active().then_some("yes"));
    }

    #[template_callback]
    fn on_motion_scale(&self, _param: glib::ParamSpec, spin: adw::SpinRow) {
        self.set_mpv_property("motion-scale", spin.value());
    }

    #[template_callback]
    fn on_motion_strength(&self, _param: glib::ParamSpec, spin: adw::SpinRow) {
        self.set_mpv_property("motion-strength", spin.value());
    }

    #[template_callback]
    fn on_motion_trace_steps(&self, _param: glib::ParamSpec, spin: adw::SpinRow) {
        self.set_mpv_property("motion-trace-steps", spin.value().round() as i64);
    }

    #[template_callback]
    fn on_motion_inpaint_threshold(&self, _param: glib::ParamSpec, spin: adw::SpinRow) {
        self.set_mpv_property("motion-inpaint-threshold", spin.value());
    }

    #[template_callback]
    fn on_motion_quality_radius(&self, _param: glib::ParamSpec, spin: adw::SpinRow) {
        self.set_mpv_property("motion-quality-radius", spin.value());
    }

    #[template_callback]
    fn on_motion_block_size_coarse(&self, _param: glib::ParamSpec, spin: adw::SpinRow) {
        // mpv requires an even block side length in [2, 64].
        let v = ((spin.value().round() as i64) / 2 * 2).clamp(2, 64);
        self.set_mpv_property("motion-block-size-coarse", v);
    }

    #[template_callback]
    fn on_motion_block_size_fine(&self, _param: glib::ParamSpec, spin: adw::SpinRow) {
        self.set_mpv_property("motion-block-size-fine", spin.value().round() as i64);
    }

    #[template_callback]
    fn on_motion_pyramid_levels(&self, _param: glib::ParamSpec, spin: adw::SpinRow) {
        let levels = match_motion_pyramid_levels(spin.value().round() as i32);
        self.set_mpv_property("motion-pyramid-levels", levels);
    }

    #[template_callback]
    fn on_motion_search_radius_coarse(&self, _param: glib::ParamSpec, spin: adw::SpinRow) {
        self.set_mpv_property("motion-search-radius-coarse", spin.value().round() as i64);
    }

    #[template_callback]
    fn on_motion_search_radius_fine(&self, _param: glib::ParamSpec, spin: adw::SpinRow) {
        self.set_mpv_property("motion-search-radius-fine", spin.value().round() as i64);
    }

    fn reset_motion_controls(&self) {
        let imp = self.imp();
        imp.motion_algo_combo.set_selected(0);
        imp.motion_visualize_combo.set_selected(0);
        imp.motion_bicubic_switchrow.set_active(false);
        imp.motion_scale_adj.set_value(1.0);
        imp.motion_strength_adj.set_value(0.0);
        imp.motion_trace_steps_adj.set_value(3.0);
        imp.motion_inpaint_threshold_adj.set_value(0.35);
        imp.motion_quality_radius_adj.set_value(0.0625);
        imp.motion_block_size_coarse_adj.set_value(8.0);
        imp.motion_block_size_fine_adj.set_value(1.0);
        imp.motion_pyramid_levels_adj.set_value(0.0);
        imp.motion_search_radius_coarse_adj.set_value(4.0);
        imp.motion_search_radius_fine_adj.set_value(1.0);
    }

    #[template_callback]
    fn on_motion_clear(&self, _button: gtk::Button) {
        self.reset_motion_controls();
        self.toast(gettext("Motion estimation settings cleared."));
    }

    #[template_callback]
    fn on_interpolation_clear(&self, _button: gtk::Button) {
        let imp = self.imp();
        imp.video_sync_combo.set_selected(0);
        imp.interpolation_combo.set_selected(0);
        imp.tscale_combo.set_selected(0);
        imp.interpolation_threshold_adj.set_value(0.01);
        imp.interpolation_preserve_switchrow.set_active(true);
        self.reset_motion_controls();

        self.toast(gettext("Frame sync and interpolation settings cleared."));
    }

    #[template_callback]
    fn on_video_deband_clear(&self, _button: gtk::Button) {
        let imp = self.imp();
        imp.deband_iterations_adj.set_value(1.0);
        imp.deband_threshold_adj.set_value(48.0);
        imp.deband_range_adj.set_value(16.0);
        imp.deband_grain_adj.set_value(32.0);

        self.toast(gettext("Deband settings cleared."));
    }

    #[template_callback]
    fn on_audio_channel(&self, _param: glib::ParamSpec, combo: adw::ComboRow) {
        let selected = combo.selected();

        if selected == 4 {
            self.set_mpv_property("af", "pan=[stereo|c0=c1|c1=c0]");
            return;
        }

        let channel = match_audio_channels(selected as i32);

        self.set_mpv_property("af", "");
        self.set_mpv_property("audio-channels", channel);
    }

    #[template_callback]
    fn on_video_aspect(&self, _param: glib::ParamSpec, combo: adw::ComboRow) {
        let panscan = match combo.selected() {
            1 => 1.0,
            _ => 0.0,
        };

        self.set_mpv_property("panscan", panscan);
    }

    #[template_callback]
    pub fn on_audio_clear(&self, _button: gtk::Button) {
        let imp = self.imp();
        imp.audio_offset_adj.set_value(0.0);
        imp.audio_channel_combo.set_selected(1);
        imp.audio_pitch_correction_switchrow.set_active(true);
        imp.audio_normalize_downmix_switchrow.set_active(false);
    }
}

fn rgba_from_settings(value: String, default: gtk::gdk::RGBA) -> gtk::gdk::RGBA {
    gtk::gdk::RGBA::parse(&value).unwrap_or(default)
}

fn rgba_to_mpv_color(rgba: (f32, f32, f32, f32)) -> String {
    format!("{}/{}/{}/{}", rgba.0, rgba.1, rgba.2, rgba.3)
}
