# CBT Dispatch

Consola de despacho de escritorio para cuarteles de bomberos, escrita íntegramente en Rust. Usa el mismo enfoque técnico de la aplicación `climx_replay`: interfaz nativa multiplataforma con `eframe/egui`, renderizado `wgpu` y audio de baja latencia con `cpal`.

## Funcionalidad

- Botones de despacho seleccionables en orden de transmisión, configurables como Quick Call II o reproducción de audio WAV.
- Síntesis en tiempo real de secuencias Motorola Quick Call II (tono A + tono B).
- Crear, editar y eliminar botones desde Configuración.
- Frecuencia y duración independientes para ambos tonos, más pausa opcional.
- Imagen, nombre y descripción configurables por botón.
- Selección de interfaz de salida de audio y volumen maestro.
- PTT físico por RTS en un puerto COM configurable (COM4 por defecto).
- Modo demo que desactiva por completo el uso del puerto COM.
- Reproducción de “solo botones” sin abrir el micrófono; activa y libera PTT automáticamente salvo en modo demo.
- Dos salidas simultáneas: interfaz de radio y monitor del operador.
- Micrófono abierto automáticamente después de los tonos, manteniendo PTT hasta el corte manual.
- Configuración persistente por usuario en Windows y Linux.

> Importante: antes de conectar la aplicación a un transmisor real, valida frecuencias, duración, nivel y procedimiento operativo con el plan de tonos y el técnico de radio de tu institución. La aplicación genera audio; no activa por sí sola un transmisor PTT.

## Desarrollo

Requiere Rust estable y las dependencias de sistema que usa `cpal`/`wgpu`.

En Windows instala **Visual Studio Build Tools 2022** con la carga de trabajo
**Desarrollo para el escritorio con C++** y luego Rust mediante `rustup`.

```powershell
cargo run
```

Compilación optimizada:

```powershell
cargo build --release
```

El ejecutable queda en `target/release/cbt-dispatch` (`cbt-dispatch.exe` en Windows).

### Modo portable

Si junto al ejecutable existe una carpeta `portable`, la aplicación usa exclusivamente
`portable/config/config.json`, `portable/assets/` y `portable/backups/`. Esto permite
distribuir un ZIP con una configuración operativa determinada sin modificar el perfil
del usuario. Si la carpeta no existe, se mantiene el almacenamiento normal en AppData.

### Linux (Debian/Ubuntu)

```bash
sudo apt install build-essential pkg-config libasound2-dev libudev-dev
cargo build --release
```
