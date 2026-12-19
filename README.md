# CBT Dispatch

Consola de despacho de escritorio para cuarteles de bomberos, escrita íntegramente en Rust. Usa el mismo enfoque técnico de la aplicación `climx_replay`: interfaz nativa multiplataforma con `eframe/egui`, renderizado `wgpu` y audio de baja latencia con `cpal`.

## Funcionalidad

- Botones de despacho seleccionables en orden de transmisión, configurables como Quick Call II o reproducción de audio WAV.
- Síntesis en tiempo real de secuencias Motorola Quick Call II (tono A + tono B).
- Crear, editar y eliminar botones desde Configuración.
- Frecuencia y duración independientes para ambos tonos, más pausa opcional.
- Imagen, nombre y descripción configurables por botón.
- Canales físicos con entrada, salida de audio y puerto serie independientes.
- Canales Zello Work con usuario o Gateway, sin interfaz de radio adicional.
- Despacho simultáneo de tonos QCII, WAV y voz por radio, por Zello o por ambos.
- PTT físico por RTS en un puerto serie configurable (COM4 en Windows, sin asignar en Linux).
- Modo demo con audio local, sin acceso a puertos serie ni a Zello Work.
- Reproducción de “solo botones” sin abrir el micrófono; activa y libera PTT automáticamente salvo en modo demo.
- Salidas simultáneas hacia los canales seleccionados y monitor del operador.
- Micrófono abierto automáticamente después de los tonos, manteniendo PTT hasta el corte manual.
- Configuración persistente por usuario en Windows y Linux.

> Antes de conectar la aplicación a un transmisor real, valida frecuencias, duración, nivel y procedimiento con el técnico de radio de tu institución. Usa un banco aislado y un canal de pruebas autorizado. El modo demo mantiene el audio local, que también podría activar un equipo con VOX.

## Ejecutables para Windows y Fedora

Descarga el archivo correspondiente de la [última versión en GitHub](https://github.com/rcacunar/CBT-Dispatch/releases/latest).
Los paquetes incluyen solo el ejecutable. Conserva tu carpeta `portable/` si
actualizas una instalación que la utiliza.

- **Windows x64**. Ejecuta `cbt-dispatch.exe`. Si falta `VCRUNTIME140.dll`,
  instala el redistribuible Microsoft Visual C++ x64.
- **Fedora Workstation 44 o 45 x86_64**. Desde la carpeta de la descarga,
  instala las bibliotecas y abre la consola con tu usuario de escritorio.

```bash
sudo dnf install alsa-lib opus systemd-libs libxkbcommon-x11 vulkan-loader
tar -xzf cbt-dispatch-linux-x86_64.tar.gz
./cbt-dispatch
```

La consola necesita un controlador gráfico compatible con wgpu. En equipos
con controladores Mesa, el paquete Vulkan es `mesa-vulkan-drivers`.
Para radio, asigna la tarjeta de audio y el puerto serie en **Configuración →
Canales**. En Linux el puerto viene sin asignar. Revisa los permisos de tu
usuario sobre el dispositivo, por ejemplo con `ls -l /dev/ttyUSB0`. Al migrar
desde Windows vuelve a seleccionar las interfaces y el puerto en Linux.

El [flujo de Linux](.github/workflows/rust-build-linux.yml) compila en Ubuntu
24.04 y abre el mismo paquete en Fedora 44 y 45 con Xvfb y Mesa. La prueba
verifica que aparezca la ventana en modo demo, con un perfil aislado.
El [flujo de Windows](.github/workflows/rust-build-windows.yml) comprueba el
ejecutable creando un perfil portable temporal. Ninguna prueba activa radios.

## Desarrollo

Requiere Rust estable y las dependencias de sistema que usa `cpal`/`wgpu`.

En Windows instala **Visual Studio Build Tools 2022** con la carga de trabajo
**Desarrollo para el escritorio con C++**, las herramientas CMake para C++ y
Rust estable MSVC mediante `rustup`. Usa la consola de desarrollador de Visual
Studio o configura `CMAKE` con la ruta a `cmake.exe` para compilar Opus.
El script de demostración también busca CMake mediante `vswhere`.

```powershell
cargo run
```

Compilación optimizada:

```powershell
cargo build --release --locked
```

El ejecutable queda en `target/release/cbt-dispatch` (`cbt-dispatch.exe` en Windows).

### Modo portable

Si junto al ejecutable existe una carpeta `portable`, la aplicación usa exclusivamente
`portable/config/config.json`, `portable/assets/` y `portable/backups/`. Esto permite
distribuir un ZIP con una configuración operativa determinada sin modificar el perfil
del usuario. En su ausencia se usa el perfil del sistema operativo.

### Linux (Fedora, Debian y Ubuntu)

Instala Rust estable y Cargo. En Fedora instala las bibliotecas de desarrollo
con el siguiente comando.

```bash
sudo dnf install gcc gcc-c++ pkgconf-pkg-config alsa-lib-devel systemd-devel opus-devel libxkbcommon-devel wayland-devel
```

En Debian o Ubuntu usa los paquetes equivalentes.

```bash
sudo apt update
sudo apt install build-essential pkg-config libasound2-dev libudev-dev libopus-dev libxkbcommon-dev libwayland-dev
```

Desde la raíz del repositorio ejecuta las pruebas y compila.

```bash
cargo test --release --locked
cargo build --release --locked
./target/release/cbt-dispatch
```

El ejecutable requiere las bibliotecas dinámicas de ALSA, udev y Opus
(`libasound.so.2`, `libudev.so.1`, `libopus.so.0`) y un controlador gráfico
compatible con wgpu. Si la distribución usa una versión de glibc más antigua
que la requerida por el paquete, compila localmente con los comandos anteriores.

En **Configuración → Canales**, elige los dispositivos de audio de Linux y
el puerto del adaptador, por ejemplo `/dev/ttyUSB0` o `/dev/ttyACM0`. Los perfiles
nuevos empiezan con **Sin PTT**. Comprueba los permisos del dispositivo serie
con `ls -l`. En Debian y Ubuntu es habitual que el acceso requiera pertenecer a
`dialout` y volver a iniciar sesión. Para un canal exclusivamente Zello basta
el micrófono si se usa voz.

## Entorno local de Windows

El script `scripts/Start-LocalDemo.ps1` compila con las versiones de `Cargo.lock`
si falta el ejecutable y prepara una configuración portable de demostración.
Requiere Rust estable MSVC y Visual Studio Build Tools con C++, como se indica arriba.

Desde la carpeta del proyecto:

```powershell
.\scripts\Start-LocalDemo.ps1
```

Para recompilar después de modificar el código:

```powershell
.\scripts\Start-LocalDemo.ps1 -Rebuild
```

Para preparar la configuración sin abrir la interfaz:

```powershell
.\scripts\Start-LocalDemo.ps1 -PrepareOnly
```

El ejecutable queda en `target/release/cbt-dispatch.exe`. La configuración de esta
instancia queda en `target/release/portable/config/config.json`; imágenes y WAV
importados se guardan en `target/release/portable/assets/`. Cada inicio con el script
activa `demo_mode = true` y deja `ptt_port = null`, conservando el resto de la
configuración. El audio sigue funcionando. Para iniciar otro perfil mediante
`cargo run`, recuerda que `target/debug` tiene su propia ubicación portable y,
si esta no existe, la aplicación utiliza AppData.

Los archivos generados bajo `target/` quedan excluidos de Git. `cargo clean`
elimina también esta configuración portable: copia la carpeta `portable/` antes
si deseas conservar botones o recursos personalizados.

## Descripción funcional

La consola permite seleccionar compañías en el orden del despacho. Cada tarjeta
representa una secuencia de dos tonos Quick Call II o un WAV. El catálogo inicial
contiene quince compañías y Comandancia, distribuido en Compañías y Otros tonos.

Hay tres formas de operación:

- **Reproducir y abrir PTT:** activa RTS si hay puerto configurado, espera el
  pre-key, reproduce los botones y pasa a voz sin soltar PTT. El operador termina
  con **Cortar transmisión**.
- **Solo botones:** reproduce la selección sin micrófono y libera automáticamente
  PTT al finalizar. En demo no abre ningún puerto serial.
- **Mantener para hablar:** permite voz sin tonos mientras el botón esté presionado
  y libera PTT al soltarlo. Se deshabilita durante un despacho automático.

La configuración permite crear, editar y eliminar botones; ajustar frecuencias,
duraciones y pausa; importar imágenes y WAV; elegir salida principal, monitor,
micrófono y puerto PTT; ajustar volumen de tonos, ganancia de voz y pre-key.
Los cambios se aplican y persisten al pulsar **Guardar cambios**.

## Descripción técnica

Es un único ejecutable nativo Rust, edición 2024, sin servidor web ni base de datos.
La interfaz usa `eframe`/`egui` 0.34 y renderizado GPU mediante `wgpu`; `cpal` maneja
captura y reproducción, `serialport` controla RTS/DTR y `hound` decodifica WAV.
`serde`/`serde_json` almacenan la configuración y `directories` resuelve las rutas
por usuario. Los botones se identifican mediante UUID.

| Módulo | Responsabilidad |
| --- | --- |
| `src/main.rs` | Ventana de 1280 × 800, inicio de la aplicación y `--reset-roster`. |
| `src/app.rs` | Pantallas de despacho y configuración, selección ordenada, tarjetas y controles PTT. |
| `src/audio.rs` | Síntesis de tonos, WAV, streams de audio, monitor, voz y puerto serial. |
| `src/zello/` | Sesiones WebSocket seguras por cuenta, permisos de transmisión por canal, audio Opus y reconexión. |
| `src/ptt.rs` | Seguimiento de la pulsación original del ratón o dedo y liberación del PTT momentáneo. |
| `src/layout.rs` | Diseño de grupos, dimensiones de las tarjetas y vista previa. |
| `src/model.rs` | Configuración y botones serializables; catálogo inicial y valores predeterminados. |
| `src/storage.rs` | Lectura/escritura JSON, recursos importados, modo portable y respaldos del roster. |

El motor convierte cada despacho en segmentos: pre-key, tono A, pausa opcional,
tono B y separación de 200 ms, o WAV seguido de esa separación. Genera tonos
senoidales con rampas de 10 ms y amplitud `volumen * 0.45`. Los WAV se convierten
a mono y, cuando hace falta, se remuestrean mediante interpolación lineal. La voz
se convierte a mono y se adapta a la frecuencia de cada salida mediante un
acumulador. Se admiten formatos CPAL F32, I16 y U16.

Los callbacks de audio comparten colas protegidas con mutex y estados atómicos
para fase, transmisión y progreso. El progreso mínimo de las salidas informa los botones
completados y la interfaz los desmarca cuando todas terminaron. El monitor es
opcional, reproduce el primer canal seleccionado según el orden de configuración
y se omite si coincide con alguna salida de radio. La apertura serial usa 9600 baudios, DTR
inactivo y RTS activo para PTT; al detener o destruir el motor se liberan los
streams y se intenta desactivar RTS/DTR.

La configuración normal reside en `%APPDATA%\CBT\CBT Dispatch\` en Windows y
en `$XDG_CONFIG_HOME/cbtdispatch/` (por defecto `~/.config/cbtdispatch/`) en Linux.
En instalaciones Linux antiguas revisa si el perfil estaba en `~/.config/config/config.json`.
Para conservarlo, copia ese JSON de CBT Dispatch y sus recursos de `assets/` al
nuevo perfil respetando las subcarpetas `config/` y `assets/`. El directorio
`portable/` junto al ejecutable tiene prioridad. `--reset-roster` sustituye los
botones por el catálogo inicial, conserva los demás ajustes y respalda el JSON
anterior cuando existe.

Las pruebas automatizadas cubren migración del JSON anterior, pulsaciones de
mouse y táctiles, geometría de controles, segmentos QCII, múltiples salidas,
remuestreo del micrófono y liberación de PTT ante fallos parciales. Los errores
asíncronos de CPAL detienen todas las rutas y liberan los puertos en la siguiente
actualización de la interfaz. Los problemas de red se gestionan por separado.
Hay avisos de APIs obsoletas de egui y no se incluye instalador. La validación de
compilación e inicio en demo no certifica audio, niveles ni PTT con hardware de radio.

### Validación de la preparación local inicial (9 de octubre de 2026)

- Revisión descargada: `3f1bc08`, rama `main`.
- Rust y Cargo: 1.96.1, toolchain `stable-x86_64-pc-windows-msvc`.
- Visual Studio Build Tools 2022 con herramientas C++ disponible.
- `cargo fmt --check`: correcto.
- `cargo test --locked`: una prueba aprobada.
- `cargo build --release --locked`: correcto, con 11 advertencias de APIs obsoletas de egui.
- Script demo ejecutado dos veces: configuración conservada, 16 botones, demo activo y puerto nulo.
- Inicio del ejecutable: ventana `CBT Dispatch` registrada y proceso respondiendo, sin mensajes en stderr.
- No se efectuaron pruebas de reproducción, micrófono ni transmisión con hardware de radio.


## Uso de varios canales y distribución de botones

En **Configuración → Canales → Agregar interfaz**, asigna a cada radio
un nombre, salida de audio, entrada de voz y puerto para RTS (o Sin PTT).
Un mismo micrófono puede alimentar varias salidas; cada entrada física se captura
una sola vez. Seleccionar el dispositivo predeterminado usa el de Windows/Linux
al iniciar la transmisión. Si un dispositivo elegido explícitamente no está
disponible, la operación se cancela sin redirigir audio a otra interfaz.

Guarda los cambios y selecciona los canales con los botones de la pantalla
principal. Los botones marcados reciben tanto los tonos/WAV como la voz. Se
inicia con el primer canal seleccionado; los canales añadidos deben seleccionarse
manualmente. Con ninguno seleccionado, los controles de transmisión quedan
deshabilitados. No se pueden cambiar canales, despachos ni ajustes durante TX;
**Cortar transmisión** detiene todas las rutas.

No asignes la misma salida física o el mismo COM a varios canales. También se
comprueba la coincidencia entre una salida explícita y la predeterminada antes de
activar PTT. Los dispositivos y streams se preparan primero; si falla la apertura
o activación de algún COM, se liberan todos los puertos que ya se habían abierto.
**Solo botones** libera los PTT al terminar las salidas locales. Una respuesta
pendiente de Zello no prolonga la portadora de radio.

Al cargar un JSON anterior se crea Canal 1 conservando entrada, salida y COM.
La migración se guarda al pulsar **Guardar cambios**. Las frecuencias, tiempos,
polaridad RTS y niveles anteriores se conservan.

**Mantener para hablar** usa un área fija y sigue la pulsación física original,
independientemente de la captura del widget y del cambio de etiqueta. Se libera
al soltar, salir del área, cancelar el contacto o perder el foco. Otro dedo no
puede tomar el control y una pulsación cancelada debe soltarse antes de reintentar.

En **Configuración → General y botones**, usa **Subir / Bajar** para reordenar
las tarjetas dentro de Compañías u Otros tonos. Para cambiar tamaños y ubicación
de grupos y tarjetas, abre **Diseño de la consola**. El orden de transmisión
sigue siendo el de selección, independientemente del diseño visual.

Las interfaces se guardan por identificador CPAL, por lo que dos tarjetas USB con
el mismo nombre pueden elegirse por separado. En las listas aparecen como
«interfaz 1», «interfaz 2», etc. Una configuración antigua por nombre solo se
resuelve automáticamente si identifica un dispositivo único; si hay varios,
se solicita volver a elegirlo en Configuración.


### Configurar y usar Zello Work

1. Asigna un usuario o una cuenta Gateway al canal de Zello Work con permiso
   para transmitir. Dedica la cuenta a esta consola y evita iniciar sesión con
   ella desde otro cliente. Consulta la [guía de Gateway de Zello](https://support.zello.com/zw/using-zello-bridge-with-radio-gateways).
2. Abre **Configuración → Canales → Agregar Zello Work**. También puedes cambiar
   el tipo de un canal existente a **Zello Work** para usar solo canales digitales.
3. Escribe el nombre que verás en la consola, la red (por ejemplo, `brigada`,
   sin URL), el usuario o Gateway, el nombre exacto del canal y la contraseña.
   Elige el mismo micrófono en todos los canales para compartir la voz.
4. Pulsa **Guardar cambios**. La contraseña se mantiene en memoria por cuenta
   y queda fuera del JSON y de los respaldos. Al volver a abrir la consola, usa
   **Ingresar contraseña de Zello** y guarda. En modo demo no hay conexión.
5. Con el modo demo desactivado y en un entorno autorizado, espera **En línea**.
   Selecciona los destinos en la consola. Para despachar por dos radios y Zello,
   marca los tres botones. Para enviar solo por Zello, deja marcado únicamente
   su botón. Los canales sin marcar quedan fuera del despacho.

**Reproducir y abrir PTT** envía la secuencia completa de QCII y WAV y después
la voz, sin soltar el PTT entre tonos y micrófono. **Solo botones** termina al
final del audio. **Mantener para hablar** envía voz mientras mantienes pulsado.
**Cortar transmisión** interrumpe el envío a todos los destinos. Si se suelta
el botón antes de que Zello confirme el inicio, se descarta el audio pendiente.

El canal muestra **Iniciando** al solicitar el turno y **TX** cuando Zello lo
concede. Si hay un problema de red o se deniega el turno, la consola indica
los canales afectados y continúa por las rutas disponibles. Sin ningún destino
disponible se cancela el envío. Al recuperar la conexión, la consola espera un
nuevo despacho y descarta los envíos anteriores.

La integración usa la [Channel API de Zello Work](https://github.com/zelloptt/zello-channel-api/blob/main/API.md)
para transmitir audio a canales de grupo. Cada cuenta abre una conexión WSS y
cada canal seleccionado solicita su propio flujo Opus mono de 48 kHz, en paquetes
de 20 ms. Se usa la misma secuencia de audio que en radio. Los móviles oyen el
tren de tonos como audio. La decodificación QCII corresponde a los receptores RF.
La red y el búfer de cada terminal pueden introducir retardo. **TX** indica la
autorización del servidor y no confirma la reproducción en cada Android.
La consola no retransmite mensajes entrantes de Zello hacia las radios.

Las pruebas usan un servidor WebSocket en memoria y salidas de radio simuladas.
Verifican la codificación y decodificación Opus, respuestas tardías o denegadas,
la liberación del PTT y la coincidencia de QCII, WAV y voz antes de codificar.
La validación final requiere un canal de prueba, un móvil y un banco de radio.

### Verificación de canales y PTT (29 de octubre de 2026)

- `cargo fmt --check`, `cargo test --locked` y `cargo build --release --locked`: correctos.
- 36 pruebas aprobadas: migración, dispositivos con nombres iguales, selección de
  canales, geometría a 900 × 600 y 1280 × 800, pulsación mouse/táctil, segmentos,
  fanout de micrófono, finalización multicanal y liberación serial ante fallos.
- Revisión de ventana nativa con la habilidad Computer Use, en perfil portable
  aislado bajo `target/ui-review`, en demo y con tonos/voz silenciados.
- Verificados selección simultánea, ajustes por canal, cambio de orden y tamaño,
  guardado JSON y aplicación de la distribución. Un gesto de mouse sobre PTT
  abrió la ruta de voz demo y finalizó con «PTT manual liberado».
- Continúan 11 advertencias existentes por APIs obsoletas de egui.
- Pendiente de banco: dos interfaces físicas, panel táctil real y COM/RTS con radios.
  No se efectuaron transmisiones por radio.


## Diseñador visual de la consola

Abre **Diseño consola** desde la cabecera principal, o entra en
**Configuración → Diseño de la consola**. El diseñador modifica el borrador de
configuración; **Guardar cambios** lo aplica y persiste. **Volver** regresa a
la consola sin aplicar el borrador. Puedes cambiar de pestaña sin perder cambios
pendientes de botones, canales o diseño.

- Selecciona Compañías u Otros tonos para editar su posición y dimensiones.
- Arrastra la cabecera del bloque en la vista previa para moverlo; usa la esquina
  inferior derecha para redimensionarlo. Los movimientos se ajustan a una
  cuadrícula de 12 x 12 que se adapta al tamaño de la ventana.
- Usa los controles de columna, fila, ancho y alto como alternativa al arrastre.
- Ajusta el ancho y alto de tarjetas independientemente para cada grupo.
- Usa **Dos columnas**, **En filas** o **Invertir grupos** para organizar rápido
  los grupos. Esas opciones conservan el tamaño de sus tarjetas.
- **Restablecer diseño** recupera dos columnas y tarjetas de 140 x 150 px;
  conserva compañías, canales, frecuencias y niveles.

Los dos grupos deben quedar dentro de la cuadrícula, sin superponerse y con al
menos 3 x 3 celdas. El diseñador señala los problemas y evita guardar un diseño
inválido. Si un JSON guardado contiene geometría inválida, la consola usa la
organización inicial para seguir mostrando los controles y permite corregirla
en el diseñador.

Las tarjetas mantienen su tamaño al seleccionarse. Cada grupo tiene desplazamiento
para sus tarjetas; si el diseño requiere más altura para mantenerlas utilizables,
el área central también se desplaza. La cabecera, los canales y los controles de
transmisión quedan fuera del área que se reorganiza. El editor se deshabilita
durante una transmisión. El orden visual de los grupos no cambia los canales
seleccionados ni el orden de emisión de los despachos.

La configuración anterior sin `console_layout` conserva las dos columnas y los
tamaños previos; el nuevo diseño queda en el mismo JSON al guardar.


### Verificación del diseñador visual (29 de octubre de 2026)

- `cargo fmt --check`, `cargo test --locked` y `cargo build --release --locked`: correctos.
- 52 pruebas aprobadas, incluidas 16 nuevas sobre modelo de diseño, arrastre,
  redimensionado, presets, límites, solapamientos, tamaños por grupo, descarte
  de borradores y desplazamiento del área central sin mover PTT.
- Revisión nativa en `target/design-review`, perfil demo aislado: se redimensionó
  Compañías a 5 x 9 celdas, se movió a columna 1/fila 1, se dio a Otros tonos un ancho
  de tarjeta diferente y se verificó el JSON y el resultado en la consola.
- La configuración operativa y los parámetros de audio/radio no se modificaron
  durante la revisión; no se activaron puertos COM ni transmisiones de radio.
- Compilación con 12 advertencias por APIs obsoletas de egui.
