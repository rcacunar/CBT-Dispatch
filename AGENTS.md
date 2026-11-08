# CBT Dispatch — guía para agentes y mantenedores

## Propósito y contexto

CBT Dispatch es una consola de despacho nativa para cuarteles de bomberos, escrita en Rust y destinada a Windows y Linux. La aplicación genera secuencias Motorola Quick Call II, controla una interfaz PTT mediante una línea serial y enruta tonos y voz hacia una interfaz de audio USB. La interfaz está pensada para operación con pantalla táctil.

El desarrollo nació tomando como referencia técnica el stack de `climx_replay` del repositorio `rcacunar/priv_climx_sensor-logger`; la funcionalidad de esta aplicación es independiente. El hardware probado expone una tarjeta de audio USB y el puerto COM4. En ese adaptador, RTS activo produce PTT/TX (LED rojo).

Esta aplicación interviene en comunicaciones de emergencia. No cambies frecuencias, tiempos, polaridad PTT ni comportamiento de liberación sin una prueba controlada. Nunca realices transmisiones de prueba en un canal operativo sin autorización.

## Stack

- Rust, edición 2024.
- `eframe`/`egui` para la interfaz nativa.
- `wgpu` para renderizado.
- `cpal` para captura y reproducción de audio.
- `serialport` para PTT por RTS.
- `serde`/`serde_json` para persistencia.
- `directories` para rutas por usuario.
- `rfd` para seleccionar imágenes.

## Estructura del código

- `src/main.rs`: inicio de eframe y comando de mantenimiento `--reset-roster`.
- `src/app.rs`: estado de la aplicación, pantalla de despacho, configuración, tarjetas y PTT táctil.
- `src/audio.rs`: síntesis QCII, streams CPAL, duplicación a salida de radio/monitor, micrófono y RTS.
- `src/layout.rs`: diseñador visual de grupos, vista previa, arrastre, tamaños y presets.
- `src/model.rs`: modelos serializables y roster inicial de 15 compañías más Comandancia.
- `src/storage.rs`: JSON, importación de imágenes, rutas administradas y respaldos.

## Flujo de transmisión automática

1. El operador selecciona botones; el orden se conserva en `selected`.
2. `AudioEngine::start_transmission` abre el puerto serial, pone DTR en falso y RTS en verdadero.
3. Se emite silencio de pre-key (`ptt_prekey_ms`).
4. Por cada botón se sintetizan tono A, pausa opcional, tono B y 200 ms de separación.
5. Al terminar cada pareja, la tarjeta se desmarca mediante `completed_buttons`.
6. Finalizados los tonos, se limpia la cola y se enruta el micrófono a la salida principal y al monitor opcional.
7. El PTT permanece activo hasta que el operador pulsa `CORTAR TRANSMISIÓN`.
8. `AudioEngine::stop` destruye streams, pone RTS y DTR en falso y libera el puerto.

No introduzcas un corte de PTT entre los tonos y la voz: las radios receptoras configuradas para Quick Call II permanecen abiertas mientras exista portadora.

## PTT táctil independiente

`MANTENER PARA HABLAR` es momentáneo. Mientras el puntero o dedo permanece presionado, abre COM/RTS y enruta el micrófono sin generar tonos. Al soltar, salir del botón o perder la presión, debe ejecutar `stop`. El botón queda deshabilitado durante una transmisión automática para impedir dos propietarios del puerto.

Si aparece `No se pudo abrir el puerto PTT COM4`, primero verifica que no exista otra instancia de CBT Dispatch u otra utilidad serial usando el puerto.

## Audio y Quick Call II

- Cada botón contiene frecuencia y duración A/B y pausa intermedia.
- El tono se sintetiza como seno con una rampa de 10 ms para evitar clics.
- La amplitud efectiva del tono es `master_volume * 0.45`.
- La ganancia de micrófono admite 0.0–2.0.
- CPAL usa los formatos predeterminados de cada dispositivo y convierte F32/I16/U16.
- El micrófono se convierte a mono y se remuestrea con acumulador hacia cada salida.
- La salida de monitor es opcional y se omite si coincide con la salida principal.

La pareja usada durante las pruebas de la Duodécima Compañía fue 600.9 Hz + 746.8 Hz, 1000 ms por tono. La Primera Compañía tiene 610.9 Hz de manera intencional. Las demás frecuencias iniciales son configurables y deben validarse contra el plan oficial antes de transmitir.

## Persistencia y archivos del usuario

En Windows, la raíz actual es:

`%APPDATA%\CBT\CBT Dispatch\`

Contiene:

- `config/config.json`: configuración activa.
- `assets/`: copias administradas de imágenes elegidas por el usuario.
- `backups/`: respaldos creados por operaciones de mantenimiento.

El JSON guarda rutas relativas como `assets/<uuid>.png`. `storage::resolve_path` mantiene compatibilidad con rutas absolutas antiguas. Al seleccionar una imagen se copia, no se elimina el original. No incorpores el directorio de datos del usuario al repositorio.

Si junto al ejecutable existe el directorio `portable/`, este reemplaza la raíz de AppData. Un paquete portable debe conservar `portable/config/config.json` y `portable/assets/`. El modo se activa por la existencia del directorio, sin argumentos adicionales.

`cbt-dispatch.exe --reset-roster` respalda el JSON actual, reemplaza solamente los botones por el roster predeterminado y conserva dispositivos, COM y niveles.

## Reglas de interfaz

- La vista principal distribuye Compañías y Otros tonos según `console_layout` sobre una cuadrícula de 12 x 12. Sin diseño guardado conserva dos columnas. El editor modifica el borrador y valida límites y superposiciones antes de guardar.
- Una tarjeta debe conservar exactamente el mismo tamaño seleccionada o no.
- La línea `ORDEN N` tiene espacio reservado incluso cuando está vacía.
- El cálculo de columnas usa el ancho de tarjeta configurado por grupo más 10 px de separación (150 px por defecto). La geometría de la tarjeta y el cálculo de columnas deben usar el mismo ancho.
- PTT, corte y selección de canales quedan fuera del área de diseño; ningún grupo debe pintar ni capturar eventos sobre esos controles. Los grupos pequeños usan un área central desplazable para conservar tarjetas utilizables.
- Los controles inferiores deben ser grandes y compatibles con uso táctil.
- El estado TX debe ser evidente y el corte siempre accesible.

## Compilación y verificación

Windows requiere Rust estable MSVC y Visual Studio Build Tools 2022 con “Desarrollo para el escritorio con C++”. Si Cargo no está en PATH en la máquina original, está en `C:\Users\TelecomCBT\.cargo\bin\cargo.exe`.

Antes de entregar cambios:

```powershell
cargo fmt --check
cargo test
cargo build --release
```

En Debian/Ubuntu:

```bash
sudo apt install build-essential pkg-config libasound2-dev libudev-dev
cargo test
cargo build --release
```

No confirmes `target*`, ejecutables, PDB, configuración operativa ni imágenes del usuario. Si Windows bloquea el ejecutable durante el enlace, hay una instancia abierta; no la cierres a la fuerza durante una operación de radio.

## Trabajo pendiente conocido

- Pruebas automatizadas del motor de segmentos y del remuestreo.
- Recuperación explícita ante errores asíncronos de CPAL.
- Empaquetado/instalador para Windows y Linux.
- Revisar advertencias de API obsoleta de egui al actualizar la dependencia.
- Calibración de desviación de audio con instrumental de servicio.
