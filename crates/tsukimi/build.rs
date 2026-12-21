use std::{
    env,
    fs,
    path::{
        Path,
        PathBuf,
    },
    process::Command,
};

fn main() {
    // These variables are passed by Meson (see crates/tsukimi/src/config.rs).
    // Track them here so Meson and direct Cargo calls share target/ safely.
    println!("cargo:rerun-if-env-changed=TSUKIMI_VERSION");
    println!("cargo:rerun-if-env-changed=TSUKIMI_LOCALEDIR");
    println!("cargo:rerun-if-env-changed=TSUKIMI_PKGDATADIR");
    println!("cargo:rerun-if-env-changed=TSUKIMI_RELEASE");
    println!("cargo:rerun-if-env-changed=TSUKIMI_GIT_VERSION");
    println!("cargo:rerun-if-env-changed=TSUKIMI_GRESOURCE_BUNDLE");
    println!("cargo:rerun-if-changed=build.rs");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "linux" {
        return;
    }

    let manifest_dir =
        PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is not set"));
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR is not set"));

    prepare_gresource(&manifest_dir, &out_dir);

    if target_os == "windows" {
        compile_po(&manifest_dir);
        #[cfg(windows)]
        embed_windows_manifest(&manifest_dir);
    }
}

fn prepare_gresource(manifest_dir: &Path, out_dir: &Path) {
    let target = out_dir.join("tsukimi.gresource");

    if let Ok(bundle) = env::var("TSUKIMI_GRESOURCE_BUNDLE")
        && !bundle.is_empty()
    {
        let bundle_path = PathBuf::from(&bundle);
        println!("cargo:rerun-if-changed={}", bundle_path.display());
        fs::copy(&bundle_path, &target).unwrap_or_else(|err| {
            panic!(
                "Failed to copy TSUKIMI_GRESOURCE_BUNDLE ({}) to {}: {err}",
                bundle_path.display(),
                target.display()
            )
        });
        return;
    }

    let resources_dir = manifest_dir.join("resources");
    let manifest_xml = resources_dir.join("resources.gresource.xml");
    println!("cargo:rerun-if-changed={}", resources_dir.display());
    println!("cargo:rerun-if-changed={}", manifest_xml.display());

    let output = Command::new("glib-compile-resources")
        .arg("--sourcedir")
        .arg(&resources_dir)
        .arg("--target")
        .arg(&target)
        .arg(&manifest_xml)
        .output()
        .expect("Failed to execute glib-compile-resources");

    if !output.status.success() {
        panic!(
            "glib-compile-resources failed with {}:\n{}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

fn compile_po(manifest_dir: &Path) {
    let po_dir = manifest_dir.join("po");
    let linguas_path = po_dir.join("LINGUAS");
    println!("cargo:rerun-if-changed={}", linguas_path.display());

    let Ok(linguas) = fs::read_to_string(&linguas_path) else {
        println!(
            "cargo:warning=Could not read {}, skipping .po compilation",
            linguas_path.display()
        );
        return;
    };

    let target_dir = env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            manifest_dir
                .parent()
                .and_then(Path::parent)
                .unwrap_or(manifest_dir)
                .join("target")
        });

    for lang in linguas
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
    {
        let po_file = po_dir.join(format!("{lang}.po"));
        println!("cargo:rerun-if-changed={}", po_file.display());

        let mo_file = target_dir
            .join("i18n")
            .join("locale")
            .join(lang)
            .join("LC_MESSAGES")
            .join("tsukimi.mo");

        if !needs_rebuild(&po_file, &mo_file) {
            continue;
        }

        if let Some(parent) = mo_file.parent() {
            fs::create_dir_all(parent).expect("Failed to create locale directory");
        }

        match Command::new("msgfmt")
            .arg(&po_file)
            .arg("-o")
            .arg(&mo_file)
            .status()
        {
            Ok(status) if status.success() => {}
            Ok(status) => {
                println!(
                    "cargo:warning=msgfmt failed for {} with {status}",
                    po_file.display()
                );
            }
            Err(err) => {
                println!("cargo:warning=msgfmt not found or failed: {err}");
                break;
            }
        }
    }
}

fn needs_rebuild(source: &Path, target: &Path) -> bool {
    let Ok(target_mtime) = fs::metadata(target).and_then(|m| m.modified()) else {
        return true;
    };
    let Ok(source_mtime) = fs::metadata(source).and_then(|m| m.modified()) else {
        return true;
    };
    source_mtime > target_mtime
}

#[cfg(windows)]
fn embed_windows_manifest(manifest_dir: &Path) {
    let manifest = manifest_dir.join("tsukimi_manifest.rc");
    println!("cargo:rerun-if-changed={}", manifest.display());
    embed_resource::compile(manifest, embed_resource::NONE)
        .manifest_optional()
        .unwrap();
}
