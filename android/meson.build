# Android platform shell for Tsukimi (not part of the Linux desktop build).
# Driven by Pixiewood (gtk-android-builder) via android/build-android.sh.
project(
    'tsukimi-android',
    'c',
    version: '26.11.1',
    license: 'GPL-3.0-or-later',
    meson_version: '>= 1.9',
)

# Make statically linked FFmpeg NEON/SSE asm linkable into shared objects.
add_project_link_arguments('-Wl,-Bsymbolic', language: ['c', 'cpp'])

gtk_dep = dependency('gtk4')
adw_dep = dependency('libadwaita-1')
glib_dep = dependency('glib-2.0')
intl_dep = dependency('intl', fallback: ['proxy-libintl', 'intl_dep'], required: false)
gst_dep = dependency('gstreamer-full-1.0', fallback: ['gstreamer-full', 'gst_full_dep'])

glib_compile_resources = find_program('glib-compile-resources')
cargo_prog = find_program('cargo')
py3 = find_program('python3')

repo_root = meson.project_source_root() / '..'

release_date = run_command(
    py3,
    '-c', 'import datetime; print(datetime.date.today().isoformat())',
    check: true,
).stdout().strip()

metainfo_conf = configuration_data()
metainfo_conf.set('VERSION', meson.project_version())
metainfo_conf.set('RELEASE_DATE', release_date)
configure_file(
    input: 'app.metainfo.xml.in',
    output: 'app.metainfo.xml',
    configuration: metainfo_conf,
)

# Install GSettings schema so Pixiewood compiles it alongside GTK's schemas.
install_data(
    repo_root / 'crates/tsukimi/resources/moe.tsuna.tsukimi.gschema.xml',
    install_dir: get_option('datadir') / 'glib-2.0/schemas',
    install_tag: 'runtime',
)

# Bundle Tsukimi's GResource for embedding into the Rust staticlib.
gres = custom_target(
    'tsukimi-gresource',
    input: repo_root / 'crates/tsukimi/resources/resources.gresource.xml',
    output: 'tsukimi.gresource',
    command: [
        glib_compile_resources,
        '--sourcedir', repo_root / 'crates/tsukimi/resources',
        '--target', '@OUTPUT@',
        '@INPUT@',
    ],
)

android_triple = host_machine.cpu_family() == 'aarch64' ? 'aarch64-linux-android' : 'x86_64-linux-android'
android_abi = host_machine.cpu_family() == 'aarch64' ? 'arm64-v8a' : 'x86_64'

cargo_profile = run_command(
    py3,
    '-c', 'import os; print("debug" if os.environ.get("TSUKIMI_ANDROID_DEBUG") == "1" else "release")',
    check: true,
).stdout().strip()

cargo_target_dir = run_command(
    py3,
    '-c', 'import os, sys; print(os.environ.get("TSUKIMI_ANDROID_CARGO_TARGET_DIR") or sys.argv[1])',
    meson.project_build_root() / 'cargo-target',
    check: true,
).stdout().strip()

cargo_build = custom_target(
    'cargo-staticlib',
    output: 'libtsukimi.a',
    depends: gres,
    build_always_stale: true,
    console: true,
    env: [
        'CARGO_TARGET_DIR=' + cargo_target_dir,
        'TSUKIMI_GRESOURCE_BUNDLE=' + gres.full_path(),
        'TSUKIMI_VERSION=' + meson.project_version(),
    ],
    command: [
        py3,
        meson.project_source_root() / 'scripts/cargo_build.py',
        '--cargo', cargo_prog.full_path(),
        '--manifest', repo_root / 'crates/tsukimi/Cargo.toml',
        '--target-dir', cargo_target_dir,
        '--triple', android_triple,
        '--abi', android_abi,
        '--profile', cargo_profile,
        '--output', '@OUTPUT@',
    ],
)

android_sysroot = run_command(
    py3,
    '-c', 'import os; print(os.environ.get("TSUKIMI_ANDROID_SYSROOT", ""))',
    check: true,
).stdout().strip()
assert(
    android_sysroot != '',
    'TSUKIMI_ANDROID_SYSROOT must be set before configuring Android build',
)
android_libdir = android_sysroot / 'lib' / android_abi

# Ship prebuilt libmpv.so (+ sibling libs, including its matching libc++_shared.so
# built with 16KB ELF alignment) into jniLibs, falling back to the NDK copy only
# when libmpv does not provide libc++_shared.so.
libcpp_path = meson.get_external_property('sys_root') / 'usr/lib' / android_triple / 'libc++_shared.so'
meson.add_install_script(
    'scripts/copy_android_libs.py',
    android_libdir,
    libcpp_path,
    get_option('libdir'),
    install_tag: 'runtime',
)

app_deps = [gtk_dep, adw_dep, glib_dep, gst_dep]
if intl_dep.found()
    app_deps += intl_dep
endif

executable(
    'tsukimi',
    'src/main.c',
    dependencies: app_deps,
    link_args: [
        cargo_target_dir / android_triple / cargo_profile / 'libtsukimi.a',
        '-L' + android_libdir,
        '-Wl,-rpath-link,' + android_libdir,
        '-Wl,-z,max-page-size=16384',
        '-lmpv',
        '-lc++_shared',
        '-llog',
        '-landroid',
        '-lOpenSLES',
    ],
    link_depends: cargo_build,
    android_exe_type: 'application',
    install: true,
)
