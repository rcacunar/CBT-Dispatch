# CBT Dispatch

Consola de despacho de escritorio para cuarteles de bomberos, escrita íntegramente en Rust. Usa el mismo enfoque técnico de la aplicación `climx_replay`: interfaz nativa multiplataforma con `eframe/egui`, renderizado `wgpu` y audio de baja latencia con `cpal`.

## Funcionalidad

- Botones de despacho seleccionables en orden de transmisión, configurables como Quick Call II o reproducción de audio WAV.
- Síntesis en tiempo real de secuencias Motorola Quick Call II (tono A + tono B).
- Crear, editar y eliminar botones desde Configuración.
- Frecuencia y duración independientes para ambos tonos, más pausa opcional.
- Imagen, nombre y descripción configurables por botón.
- Canales seleccionables con entrada, salida de audio y puerto COM independientes.
- Selección simultánea de uno o varios canales para tonos y voz, con volumen maestro.
- PTT físico por RTS en un puerto COM configurable (COM4 por defecto).
- Modo demo que desactiva por completo el uso del puerto COM.
- Reproducción de “solo botones” sin abrir el micrófono; activa y libera PTT automáticamente salvo en modo demo.
- Salidas simultáneas hacia los canales seleccionados y monitor del operador.
- Micrófono abierto automáticamente después de los tonos, manteniendo PTT hasta el corte manual.
- Configuración persistente por usuario en Windows y Linux.

> Importante: antes de conectar la aplicación a un transmisor real, valida frecuencias, duración, nivel y procedimiento operativo con el plan de tonos y el técnico de radio de tu institución. La aplicación genera audio y puede activar PTT mediante RTS en el puerto serial configurado; el modo demo desactiva el acceso al puerto.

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

La configuración normal reside en `%APPDATA%\CBT\CBT Dispatch\`. El directorio
`portable/` junto al ejecutable tiene prioridad. `--reset-roster` sustituye los
botones por el catálogo inicial, conserva los demás ajustes y respalda el JSON
anterior cuando existe.

Las pruebas automatizadas cubren migración del JSON anterior, pulsaciones de
mouse y táctiles, geometría de controles, segmentos QCII, múltiples salidas,
remuestreo del micrófono y liberación de PTT ante fallos parciales. Los errores
asíncronos de audio detienen todas las rutas y liberan los puertos en la siguiente
actualización de la interfaz; no hay reconexión automática.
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

En **Configuración → Canales de comunicación**, agrega canales y asigna a cada
uno un nombre, salida hacia radio, entrada de voz y COM para RTS (o Sin PTT).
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
**Solo botones** espera a la salida más lenta antes de liberar los PTT.
El modo demo desactiva los puertos de todos los canales y mantiene el audio.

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
