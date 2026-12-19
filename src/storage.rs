use crate::model::AppConfig;
use anyhow::{Context, Result};
use directories::ProjectDirs;
use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

fn app_dir() -> Result<PathBuf> {
    if let Ok(executable) = std::env::current_exe()
        && let Some(executable_dir) = executable.parent()
    {
        let portable_dir = executable_dir.join("portable");
        if portable_dir.is_dir() {
            return Ok(portable_dir);
        }
    }

    let dirs = ProjectDirs::from("cl", "CBT", "CBT Dispatch")
        .context("No fue posible determinar la carpeta de configuración")?;
    // Only Windows appends a "config" component to the application directory.
    // On Linux the parent would be the shared XDG_CONFIG_HOME of all apps.
    #[cfg(not(windows))]
    return Ok(dirs.config_dir().to_path_buf());
    #[cfg(windows)]
    dirs.config_dir()
        .parent()
        .map(Path::to_path_buf)
        .context("No fue posible determinar la carpeta de la aplicación")
}

fn config_path() -> Result<PathBuf> {
    Ok(app_dir()?.join("config").join("config.json"))
}

pub fn import_image(source: &Path) -> Result<String> {
    let extension = source
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("png")
        .to_ascii_lowercase();
    let relative = PathBuf::from("assets").join(format!("{}.{}", Uuid::new_v4(), extension));
    let destination = app_dir()?.join(&relative);
    fs::create_dir_all(destination.parent().context("Ruta de imagen no válida")?)?;
    fs::copy(source, &destination).with_context(|| {
        format!(
            "No se pudo importar {} a {}",
            source.display(),
            destination.display()
        )
    })?;
    Ok(relative.to_string_lossy().replace('\\', "/"))
}

pub fn import_audio(source: &Path) -> Result<String> {
    let extension = source
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("wav")
        .to_ascii_lowercase();
    let relative = PathBuf::from("assets").join(format!("{}.{}", Uuid::new_v4(), extension));
    let destination = app_dir()?.join(&relative);
    fs::create_dir_all(destination.parent().context("Ruta de audio no válida")?)?;
    fs::copy(source, &destination)
        .with_context(|| format!("No se pudo importar {}", source.display()))?;
    Ok(relative.to_string_lossy().replace('\\', "/"))
}

pub fn resolve_path(stored_path: &str) -> PathBuf {
    let path = PathBuf::from(stored_path);
    if path.is_absolute() {
        path
    } else {
        app_dir().unwrap_or_default().join(path)
    }
}

pub fn load() -> Result<AppConfig> {
    let path = config_path()?;
    if !path.exists() {
        return Ok(AppConfig::default());
    }
    let data =
        fs::read_to_string(&path).with_context(|| format!("No se pudo leer {}", path.display()))?;
    let mut config: AppConfig =
        serde_json::from_str(&data).context("La configuración guardada no es válida")?;
    config.ensure_channels();
    Ok(config)
}

pub fn save(config: &AppConfig) -> Result<()> {
    config.validate_channels().map_err(anyhow::Error::msg)?;
    config.validate_layout().map_err(anyhow::Error::msg)?;
    let mut config = config.clone();
    config.ensure_console_layout();
    // Legacy versions only understand physical routes. Never expose a stale COM
    // assignment when the last radio has been converted to a Zello channel.
    let radio = config
        .channels
        .iter()
        .find(|channel| channel.zello.is_none());
    config.output_device = radio.and_then(|c| c.output_device.clone());
    config.input_device = radio.and_then(|c| c.input_device.clone());
    config.ptt_port = radio.and_then(|c| c.ptt_port.clone());
    let path = config_path()?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let data = serde_json::to_string_pretty(&config)?;
    fs::write(&path, data).with_context(|| format!("No se pudo guardar {}", path.display()))
}

pub fn reset_button_roster() -> Result<PathBuf> {
    let path = config_path()?;
    let backup = app_dir()?.join("backups").join(format!(
        "config-antes-de-15-companias-{}.json",
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs()
    ));
    if path.exists() {
        fs::create_dir_all(backup.parent().context("Ruta de respaldo no válida")?)?;
        fs::copy(&path, &backup)?;
    }
    let mut config = load()?;
    config.buttons = AppConfig::default().buttons;
    save(&config)?;
    Ok(backup)
}
