//! A one-shot root-manager module that installs or removes the saved manager
//! APK after Android boots.  Recovery cannot run Android's package manager,
//! so the work is handed to the root manager's boot-time module loader.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

const MODULE_ID: &str = "skyward-manager-installer";
const MODULE_PATH: &str = "/data/adb/modules/skyward-manager-installer";
const LOG_PATH: &str = "/data/adb/skyward/manager-install.log";

fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn module_prop(remove: bool) -> String {
    let name = if remove { "Skyward Root Manager uninstaller" } else { "Skyward Root Manager installer" };
    let description = if remove {
        "Removes the saved root manager app after Android boots."
    } else {
        "Installs the saved root manager app after Android boots."
    };
    format!(
        "id={MODULE_ID}\nname={name}\nversion=1\nversionCode=1\nauthor=Skyward\ndescription={description}\n"
    )
}

fn install_script(apk: &Path, size: u64, package: &str) -> String {
    format!(
        r#"#!/system/bin/sh
APK={apk}
APK_SIZE={size}
PACKAGE={package}
MODULE_ID='{MODULE_ID}'
MODDIR='{MODULE_PATH}'
LOG='{LOG_PATH}'
boot_attempt=0
while [ "$(getprop sys.boot_completed)" != "1" ] && [ "$boot_attempt" -lt 180 ]; do
  sleep 1
  boot_attempt=$((boot_attempt + 1))
done
mkdir -p "$(dirname "$LOG")" 2>/dev/null
: > "$LOG" 2>/dev/null
result=1
attempt=0
while [ "$attempt" -lt 60 ]; do
  cat "$APK" | /system/bin/pm install -S "$APK_SIZE" -r --user 0 >/dev/null 2>&1
  result=$?
  [ "$result" -eq 0 ] && break
  echo "Package Manager attempt $((attempt + 1)) failed ($result)" >> "$LOG" 2>/dev/null
  attempt=$((attempt + 1))
  sleep 2
done
if [ "$result" -eq 0 ]; then
  if [ -x /data/adb/ksud ]; then
    /data/adb/ksud module uninstall "$MODULE_ID" >/dev/null 2>&1
  else
    touch "$MODDIR/remove"
  fi
fi
"#,
        apk = quote(&apk.display().to_string()),
        size = size,
        package = quote(package),
    )
}

fn remove_script(package: &str) -> String {
    format!(
        r#"#!/system/bin/sh
PACKAGE={package}
MODULE_ID='{MODULE_ID}'
MODDIR='{MODULE_PATH}'
LOG='{LOG_PATH}'
boot_attempt=0
while [ "$(getprop sys.boot_completed)" != "1" ] && [ "$boot_attempt" -lt 180 ]; do
  sleep 1
  boot_attempt=$((boot_attempt + 1))
done
mkdir -p "$(dirname "$LOG")" 2>/dev/null
: > "$LOG" 2>/dev/null
result=1
attempt=0
while [ "$attempt" -lt 30 ]; do
  if ! /system/bin/pm path "$PACKAGE" >/dev/null 2>&1; then
    result=0
    break
  fi
  /system/bin/pm uninstall "$PACKAGE" >> "$LOG" 2>&1
  result=$?
  [ "$result" -eq 0 ] && break
  attempt=$((attempt + 1))
  sleep 2
done
if [ "$result" -eq 0 ]; then
  if [ -x /data/adb/ksud ]; then
    /data/adb/ksud module uninstall "$MODULE_ID" >/dev/null 2>&1
  else
    touch "$MODDIR/remove"
  fi
fi
"#,
        package = quote(package),
    )
}

/// Stage the one-shot module under `adb_root`.  The supplied APK is read by
/// the boot script from its saved path; the manager itself is not replaced.
fn stage_at(adb_root: &Path, apk: &Path, package: &str, size: u64, remove: bool) -> Result<(), String> {
    let modules = adb_root.join("modules");
    let module = modules.join(MODULE_ID);
    fs::create_dir_all(&module).map_err(|e| format!("不能创建管理模块目录：{e}"))?;
    fs::create_dir_all(adb_root.join("skyward")).map_err(|e| format!("不能创建管理日志目录：{e}"))?;
    let script = if remove { remove_script(package) } else { install_script(apk, size, package) };
    fs::write(module.join("module.prop"), module_prop(remove)).map_err(|e| format!("不能写入 module.prop：{e}"))?;
    fs::write(module.join("service.sh"), script).map_err(|e| format!("不能写入 service.sh：{e}"))?;
    fs::set_permissions(module.join("service.sh"), fs::Permissions::from_mode(0o755))
        .map_err(|e| format!("不能设置 service.sh 权限：{e}"))?;
    fs::write(module.join("skip_mount"), "").map_err(|e| format!("不能写入 skip_mount：{e}"))?;
    let _ = fs::remove_file(module.join("remove"));
    Ok(())
}

/// Remove the manager app with this package when Android next boots.  No
/// saved APK is needed: the package the selected provider's manager row
/// names is enough.
pub(super) fn stage_remove(package: &str) -> Result<(), String> {
    stage_at(Path::new("/data/adb"), Path::new("/data/media/0/manager-remove.apk"), package, 0, true)
}

/// Install or remove the manager app represented by the saved APK when
/// Android next boots.  The APK's own manifest names its package.
pub(super) fn stage(apk: &str, remove: bool) -> Result<(), String> {
    // The manager is saved under /sdcard while recovery runs.  The boot
    // script runs before the FUSE mount may be up, so use the backing path.
    let normalized = if let Some(rest) = apk.strip_prefix("/sdcard/") {
        format!("/data/media/0/{rest}")
    } else if let Some(rest) = apk.strip_prefix("/storage/emulated/0/") {
        format!("/data/media/0/{rest}")
    } else {
        apk.to_string()
    };
    let path = Path::new(&normalized);
    let meta = fs::metadata(path).map_err(|e| format!("读不到管理器 APK：{e}"))?;
    let package = crate::appicon::read_apk(path)
        .package
        .ok_or_else(|| "管理器 APK 没有可读的包名".to_string())?;
    stage_at(Path::new("/data/adb"), path, &package, meta.len(), remove)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_install_script_uses_the_saved_apk_and_package() {
        let script = install_script(Path::new("/data/media/0/Download/Skyward/Manager.apk"), 1234, "me.weishu.kernelsu");
        assert!(script.contains("APK='/data/media/0/Download/Skyward/Manager.apk'"));
        assert!(script.contains("APK_SIZE=1234"));
        assert!(script.contains("PACKAGE='me.weishu.kernelsu'"));
        assert!(script.contains("pm install -S \"$APK_SIZE\" -r --user 0"));
        assert!(script.contains("ksud module uninstall"));
    }

    #[test]
    fn the_remove_script_uninstalls_and_removes_its_module() {
        let script = remove_script("me.weishu.kernelsu");
        assert!(script.contains("PACKAGE='me.weishu.kernelsu'"));
        assert!(script.contains("pm uninstall"));
        assert!(script.contains("touch \"$MODDIR/remove\""));
    }

    #[test]
    fn staging_writes_the_module_and_its_scripts() {
        let root = std::env::temp_dir().join(format!("skyward-manager-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let ok = stage_at(&root, Path::new("/data/media/0/manager.apk"), "me.weishu.kernelsu", 42, false);
        assert!(ok.is_ok(), "staging should succeed: {ok:?}");
        let module = root.join("modules").join(MODULE_ID);
        assert!(module.join("module.prop").is_file());
        assert!(module.join("service.sh").is_file());
        assert!(module.join("skip_mount").is_file());
        let script = std::fs::read_to_string(module.join("service.sh")).unwrap();
        assert!(script.contains("PACKAGE='me.weishu.kernelsu'"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_shell_quote_survives_an_apostrophe() {
        assert_eq!(quote("a'b"), "'a'\\''b'");
    }
}
