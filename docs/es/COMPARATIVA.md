# Comparativa: FATX · freeXplorer-rs original · esta versión

Tres herramientas para trabajar con los discos de la Xbox 360 (FATX/XTAF) desde un PC, puestas lado a lado: qué hace
cada una, cómo lo hace, qué le falta, y qué no tiene ninguna. Revisada el 21 de diciembre de 2026 contra el código de
las tres y contra la página de FATX de la wiki de free60.

- **FATX** es el proyecto de SourceForge de Christophe Duverger, versión 1.20 (4 de noviembre de 2026).
- **freeXplorer-rs original** es el repositorio de GitHub `AlvaroEPena/freeXplorer-rs`, versión 1.0.0.
- **Esta versión** es este fork, versión 1.0.0-rc.2, con todo lo hecho hasta ahora (ver
  [CHANGES_REVIEW.md](../../CHANGES_REVIEW.md)).

## Cómo leer esto, y de dónde sale cada dato

| símbolo | significa |
|---|---|
| ✅ | lo tiene |
| 🟡 | lo tiene a medias o con limitaciones que se explican |
| ❌ | no lo tiene |
| ❔ | **no pude comprobarlo**: ni el manual ni el código lo aclaran. No quiere decir que no exista |

- **FATX:** leí su `README`, `TODO`, `BUGS`, `ChangeLog`, las páginas de manual de sus seis comandos (`fatx`, `fusefatx`,
  `mkfs.fatx`, `fsck.fatx`, `label.fatx`, `unrm.fatx`) **y su código fuente** (`src/` y `tests/`). **No lo compilé ni lo
  ejecuté** (pide C++26, FUSE 3 y Boost), así que lo que dice su columna es lo que sus manuales y su código muestran, no
  algo que haya visto funcionar.
- **Original:** leí su código fuente completo, lo compilé y ejecuté sus 225 pruebas (todas pasan) en Linux x86_64 con Rust
  1.100.1. Lo que marco ❌ en su columna lo comprobé en el código: no existe el comando, la opción ni el módulo.
- **Esta versión:** compilada con `--locked`; `cargo fmt --check` y `cargo clippy -D warnings` no dan avisos; sus 528
  pruebas pasan. Todo lo que pongo ✅ se comprobó con pruebas automáticas o leyendo el código. **Nada se probó con un
  disco real en esta revisión**; lo que el autor afirma haber probado en hardware (README) lo cito como suyo.
- **free60:** la página [FATX](https://free60.org/System-Software/Systems/FATX) de la wiki. Es una wiki de la comunidad,
  no una especificación oficial, y ella misma marca varios campos con `?`. La uso para contrastar los tres programas en
  la sección 6, no como verdad definitiva.

## En una frase cada uno

- **FATX** es la herramienta de Linux de línea de comandos: montar con FUSE, formatear, etiquetar, comprobar y reparar, y
  recuperar borrados, con un buen trabajo de calidad de código (581 casos de prueba, sanitizadores, valgrind). No tiene
  ventana, ni copias de seguridad, ni soporte documentado para Windows o macOS.
- **freeXplorer-rs original** es la alternativa multiplataforma con ventana: abrir discos duros e imágenes, copiar archivos,
  montar, formatear, copias de seguridad y restauración, y comprobar un volumen, en Windows y Linux, sin instalador. No
  abre memorias USB, unidades de memoria ni discos de kit, y su reparación se limita a liberar clústeres huérfanos.
- **Esta versión** parte del original y añade lo que cada uno de los otros dos tiene en su especialidad (reparar, recuperar
  borrados, probar cambios antes de escribirlos, abrir USB y unidades de memoria) más protecciones nuevas, y deja anotado
  lo que aún falta.

## 1. Identidad

| | FATX 1.20 | freeXplorer-rs original 1.0.0 | Esta versión 1.0.0-rc.2 |
|---|---|---|---|
| Autor / origen | Christophe Duverger (SourceForge) | AlvaroEPena (GitHub) | partiendo del original (AlvaroEPena) |
| Lenguaje | C++ (C++26, CMake 3.30) | Rust | Rust (necesita 1.95 o más) |
| Licencia | GPL-3.0 | GPL-3.0 | GPL-3.0 |
| Interfaz | solo línea de comandos (5 programas + `fatx` que los agrupa) | ventana (egui) y línea de comandos (`freexplorer-rs`) | ventana y línea de comandos |
| Instalación | compilar con CMake; `INSTALL` y paquetes de manual | un ejecutable por programa, sin instalador | igual; con guía de instalación por sistema, regla `udev` y archivo `.desktop` |
| Sistemas | Linux con FUSE 3; Windows y macOS no documentados | Windows y Linux; macOS escrito pero sin ejecutar | Windows y Linux; macOS escrito pero sin ejecutar (igual que el original) |
| Montaje | FUSE | WinFsp (Windows), FUSE (Linux), macFUSE (macOS) | igual que el original |
| Documentación | `README`, `INSTALL`, 6 páginas de manual | solo `README.md` | `README`, guías de CLI, ventana y compilación, 2 páginas de manual, plan de pruebas físicas, registro de cambios, y todo en español e inglés |
| Integración continua | ❔ (el paquete trae scripts de cobertura y de análisis, pero no una configuración de CI) | ❌ (no trae `.github`) | ✅ 4 workflows: CI, cobertura, fuzzing semanal y Release para seis destinos |

## 2. Qué hace cada uno, área por área

### Qué puede abrir

| | FATX | Original | Esta versión |
|---|---|---|---|
| Disco duro de consola | ✅ (`--table hd`, por defecto) | ✅ | ✅ |
| Imagen de disco o de una partición | ✅ (archivo normal, `--table file`) | ✅ | ✅ |
| Memoria USB que preparó la consola | ✅ (`--table usb`; arreglado en 1.17) | ❌ | ✅ (carpeta `Xbox360` con los `Data0000...`) |
| Unidad de memoria (MU) | ✅ (`--table mu`) | ❌ | ✅ (reconocida; sin probar con una real) |
| Disco de kit de desarrollo | ✅ (`--table kit`) | ❌ | ✅ (reconocido; sin probar con uno real) |
| Forzar desplazamiento y tamaño | ✅ (`--offset`, `--size`; el tamaño solo con `--offset` o con una imagen) | ❌ (`info` muestra los desplazamientos, pero no se pueden fijar) | ✅ (`--offset`, `--size`) |
| Nombres de partición | `sc gc se1 se2 xdv x1 x2` | `content compat sysext sysext2` y alias (`syscache` y `gamecache` se muestran, pero no son FATX) | los dos juegos de nombres (`sc gc se1 se2 xdv x1 x2` y `content compat sysext sysext2 syscache gamecache dashboard`) |
| Sector de seguridad (serie y sectores que la consola puede usar) | ❌ (no lo lee) | ✅ | ✅ |
| Disco con sectores de 4096 bytes | ❔ (su código usa bloques fijos de 512 bytes) | 🟡 (su capa de dispositivo completa sectores sueltos leyendo, cambiando y escribiendo; sin pruebas con una unidad de 4096) | ✅ probado con una unidad simulada (formato, copia, respaldo, cambios de prueba, `put` y `get` de la CLI) |

### Archivos

| | FATX | Original | Esta versión |
|---|---|---|---|
| Listar | por el montaje | ✅ `ls`, con `-l` | ✅ `ls`, con `-l` |
| Copiar del disco al PC | por el montaje | ✅ `get` | ✅ `get`; salta carpetas dañadas que dan vueltas; modo tolerante con informe de sectores ilegibles |
| Copiar del PC al disco | por el montaje | ✅ `put` | ✅ `put`; `--dry-run`, y `--verify` que relee y compara SHA-256 |
| Crear carpeta, borrar, mover | por el montaje | ✅ `mkdir`, `rm -r`, `mv` | ✅ `mkdir`, `rm -r`, `mv` |
| Nombres de más de 42 caracteres | ✅ `--cutname` (trunca; puede repetir nombres) | ❌ | ✅ `--cutname` (acorta con un código del nombre completo, para que no se repitan) |
| Enlaces simbólicos del PC | ❌ (no implementa la operación `symlink` de FUSE) | ❔ (el código no los trata aparte) | se saltan y se cuentan como fallo, nunca se siguen |

### Montaje

| | FATX | Original | Esta versión |
|---|---|---|---|
| Solo lectura | ✅ `-t` | ✅ (por defecto) | ✅ (por defecto) |
| Lectura y escritura | ✅ | ✅ `--rw` | ✅ `--rw` |
| Letra de unidad (Windows) | — | ✅ `--letter` | ✅ `--letter` |
| Carpeta de montaje (Linux/macOS) | ✅ | ✅ `--folder` | ✅ `--folder` (con comprobaciones de que se puede usar) |
| Todas las particiones a la vez | ❌ (una por montaje) | ✅ `all` | ✅ `all` |
| Propietario y permisos | ✅ `--uid --gid --mask` | ❌ | ✅ `--uid --gid --mask` |
| Opciones de FUSE (`-o`) | ✅ | ❌ | ✅ |
| Segundo plano | ✅ (por defecto se separa; `-f` lo evita) | ❌ (se queda en primer plano; Enter o Ctrl+C desmontan) | ✅ `--background` con `--log` |
| Desmontar solo pasado un tiempo | ❌ | ✅ `--hold` | ✅ `--hold` |
| Probar cambios sin escribir en el disco | ✅ `--diff` | ❌ | ✅ `--diff`, y la ventana tiene modo de prueba |
| **Ver archivos borrados dentro del montaje** | ✅ `fusefatx -r` | ❌ | ❌ (ver las brechas, más abajo) |

### Formatear

| | FATX | Original | Esta versión |
|---|---|---|---|
| Crear un sistema de archivos | ✅ `mkfs.fatx` | ✅ `format` | ✅ `format` |
| Elegir partición | ✅ `-p` | ✅ `--partitions` | ✅ `--partitions` |
| Disco entero como consola (todas las particiones) | 🟡 (por partición) | ✅ `--all` (y `--whole`) | ✅ `--all` (y `--whole`) |
| Solo la partición de compatibilidad Xbox 1 | ✅ `-p x1` | ✅ `--partitions compat` | ✅ |
| Tamaño de clúster | ✅ `-c` (en sectores de 512 bytes; el valor por defecto en particiones pequeñas puede ser menor de 4 KiB, ver sección 6) | ✅ `--cluster-size` | ✅ `--cluster-size` (de 4 KiB a 64 KiB) |
| Etiqueta | ✅ `-l` | ✅ `--label` | ✅ `--label` |
| Limitar el tamaño de Content | 🟡 `--size` (solo con `--offset` o con una imagen) | ✅ `--content-size` | ✅ `--content-size` |
| Ensayo sin escribir | ✅ `-t` | ✅ `--dry-run` | ✅ `--dry-run` |
| Preguntas / automático | `-a`, `-n`, `-y` | pide escribir `disk N`; `--confirm`, `--yes` | pide escribir `disk N` o `yes`; `--confirm`, `--yes` |
| Imagen vacía para practicar | 🟡 formatea un archivo normal que ya exista (`--table file`); no vi un comando que lo cree | ✅ `new-image` | ✅ `new-image` |

### Etiqueta del volumen

| | FATX | Original | Esta versión |
|---|---|---|---|
| Ver | ✅ `label.fatx` | ✅ (la muestra `info` y la ventana) | ✅ `label` (y botón en la ventana) |
| Cambiar después de formatear | ✅ `label.fatx -l` | ❌ (solo se fija al formatear con `--label`) | ✅ `label` |

### Copias de seguridad

| | FATX | Original | Esta versión |
|---|---|---|---|
| Copia completa a un archivo | ❌ | ✅ `backup` | ✅ `backup` |
| Suma de comprobación y verificación | ❌ | ✅ `.sha256`, comprobada al restaurar | ✅ igual, y relee la copia tras vaciar la caché del sistema |
| No guarda las partes vacías | ❌ | ✅ (`--no-sparse` para guardarlas) | ✅ (`--no-sparse` para guardarlas) |
| Restaurar a otro disco | ❌ | ✅ `restore`, `--keep-header`; exige que el destino no sea menor | ✅ igual |
| Disco que falla: seguir y avisar | ❌ | ❌ | ✅ `--tolerate-read-errors` en dos pasadas, informe de sectores ilegibles, copia marcada como incompleta, tope de lo ilegible |
| Entre unidades de 512 y de 4096 | ❌ | 🟡 (el código trata sectores sueltos; sin pruebas que lo cubran) | ✅ probado en los dos sentidos |

### Comprobar y reparar

| | FATX | Original | Esta versión |
|---|---|---|---|
| Comprobar sin cambiar nada | ✅ `fsck.fatx -t` | ✅ `fsck` | ✅ `fsck` |
| Reparar | ✅ `fsck.fatx` (corrige lo que encuentra; el manual no lista qué) | 🟡 `fsck --fix` solo libera los clústeres huérfanos; lo demás lo avisa pero no lo arregla | ✅ `fsck --fix`, preguntando cada reparación |
| Modo automático | ✅ `-a` (y `-y`, `-n`) | ❌ (`--fix` es todo o nada) | ✅ `--auto` (solo lo que no pierde nada); `--yes`; `--no` |
| Cadenas rotas, tamaños, clústeres compartidos | ✅ (en general) | ❌ (los detecta, no los repara) | ✅ cortar, fijar tamaño, copia propia, vaciar |
| Clústeres que no son de nadie | 🟡 `unrm.fatx` recupera cadenas perdidas de la FAT (`--nofat` lo desactiva); el `TODO` de FATX dice que `fsck` aún no escanea todos los bloques para encontrar entradas perdidas | 🟡 los libera (los pierde) | ✅ se mueven a `lost_found` como `FILE000`...; liberarlos es una opción aparte y nunca automática |
| Carpeta ilegible (entradas con nombre imposible) | ❔ | ❌ (solo avisa de que no puede leerla) | ✅ marcar las entradas como borradas |
| Carpeta ilegible que no se salva | ❔ | ❌ | ✅ sacarla del árbol conservando sus clústeres y una nota en `lost_found/README.txt` |
| Carpeta con más de 4096 entradas | ❔ | ❌ | ✅ terminarla tras las 4096 que lee la consola |
| Desactivar la comprobación de la FAT | ✅ `-f` | ❌ | ❌ |
| Pruebas de reparación con daños al azar | ❔ | ❌ | ✅ hasta 20.000 volúmenes dañados por prueba |

### Recuperar archivos borrados

| | FATX | Original | Esta versión |
|---|---|---|---|
| Buscar borrados | ✅ `unrm.fatx` | ❌ | ✅ `recover` |
| Cómo adivina los clústeres | ✅ desde el primero, los libres hasta llegar al tamaño; la fecha manda (`--nodate` lo quita) | — | ✅ lo mismo, y un archivo y otro se comparan sin quitarle clústeres a ninguno |
| Dice lo seguro que está de cada uno | ❔ (el manual no habla de niveles) | — | ✅ `intact`, `scattered`, `contested`, `lost` |
| Recuperar a una carpeta del PC | ✅ `--local` (no escribe en el disco) | — | ✅ `--extract`, con un informe de lo que vale cada archivo |
| **Restaurar en su sitio dentro del volumen** | ✅ (por defecto en `unrm`) | — | ❌ (pendiente) |
| Incluir cadenas de clústeres sueltas | ✅ (`--nolost` lo quita) | — | ✅ (`--no-leaked-chains` lo quita) |
| No escribe nunca en el disco | solo con `-l` o `-t` | — | ✅ siempre |
| Entra en bucle con carpetas que se apuntan a sí mismas | ❔ | — | ✅ corregido (antes sí) |

### Probar los cambios antes de escribirlos

| | FATX | Original | Esta versión |
|---|---|---|---|
| Archivo de cambios aparte (`--diff`) | ✅ en todos sus programas (el disco no se toca) | ❌ | ✅ en todos los comandos |
| Ver qué cambiaría | ❔ (no encontré ningún programa que lo revise) | ❌ | ✅ `diff list` (añadido, cambiado, quitado) |
| Aplicarlo al disco | ❔ (no encontré ningún programa que lo aplique) | ❌ | ✅ `diff apply`, tras una copia verificada de todo el disco; se puede reanudar si se corta |
| Descartarlo | ❔ | ❌ | ✅ `diff discard` |
| Sirve para el mismo disco por otro puerto o adaptador (512/4096) | ❔ | ❌ | ✅ |
| Deshacer lo aplicado | ❔ | ❌ | ❌ (pendiente) |

### Seguridad

| | FATX | Original | Esta versión |
|---|---|---|---|
| Se niega a escribir en el disco del sistema o con volúmenes montados | ❔ | ✅ (`--allow-pc-disk` lo salta) | ✅ igual |
| Hay que escribir el nombre del disco para borrar | ❔ (pregunta antes; `-y`, `-n` y `-a` responden por ti) | ✅ | ✅ |
| Se niega a escribir en un volumen con errores estructurales | ❔ | ❌ | ✅ (copiar datos fuera sigue permitido) |
| Códigos de salida | suma de condiciones (0, 8, 16, y los de FUSE) | 0, 1, 2 y 130 | 0, 1, 2 y 130 |

### Calidad del código y de las pruebas

| | FATX | Original | Esta versión |
|---|---|---|---|
| Pruebas | ✅ 581 casos (googletest, 9 archivos en `tests/`) y guiones de integración | ✅ 225 (núcleo 158, CLI 27, plataforma 22, ventana 14, montaje 4) | ✅ 528 (núcleo 324, CLI 97, montaje 31, plataforma 30, ventana 46) |
| Análisis de memoria y concurrencia | ✅ cobertura, código muerto, sanitizadores, memcheck, helgrind, drd | n.a. (Rust) | n.a. (Rust) |
| Código `unsafe` | n.a. (C++) | 25 bloques, también en Linux y macOS; sin `forbid`/`deny(unsafe_code)` | 10 bloques, todos solo de Windows y aislados; el resto de los crates lo prohíbe el compilador (`forbid`/`deny(unsafe_code)`) |
| Fuzzing | ❔ | ❌ | ✅ `cargo-fuzz`: escáner, volumen (con reparación), lector de cambios y de preferencias; encontró y corrigió un bucle real |
| Disco que falla / corte de luz simulados | ❔ | ❌ | ✅ |
| Sectores de 4096 simulados | ❔ | ❌ | ✅ |
| Cobertura de pruebas medida | ✅ (`generate_coverage.py`) | ❌ | ✅ (`scripts/coverage.sh` y el workflow `coverage.yml`) |
| Probado en hardware real | ❔ | lo afirma el autor, en parte (ver su README) | lo afirma el autor, en parte; **esta revisión no probó nada en hardware** |

## 3. Lo que FATX hace y esta versión aún no

Brechas honestas, para no dar por hecho que esta versión lo cubre todo:

1. **Ver los archivos borrados dentro del montaje** (`fusefatx -r`): los borrados aparecen en una carpeta, de solo lectura,
   y se copian con el explorador de archivos. Aquí `recover` los lista y los extrae, pero el montaje no los muestra.
2. **Restaurar un borrado en su sitio**, dentro del volumen (`unrm.fatx` sin `--local`). Aquí solo se extraen al PC.
3. **Elegir por línea de comandos cómo se recupera** (`--nodate`: no dar preferencia a las fechas; `--nofat`: no recuperar
   cadenas perdidas de la FAT; `--nolost`: no conservar cadenas perdidas). Aquí hay `--no-leaked-chains` pero no el control
   de fechas.
4. **Desactivar la comprobación de la FAT** en `fsck` (`-f`), útil si la FAT es lo que está dañado y se quiere ver el resto.
5. **Responder `no` a todo de una vez** (`-n`) en el formateo: aquí hay `--yes` y la confirmación escrita, pero no el `-n`.
6. **Código de salida compuesto** por sumas (8 operativo, 16 uso), que permite distinguir causas en un guion.
7. **Un solo hilo (`-s`) y depuración de FUSE (`-d`)** en el montaje.
8. **Revisión de calidad de memoria** (valgrind, helgrind, drd, sanitizadores). En Rust casi todo no aplica: esta versión
   tiene 10 bloques `unsafe`, todos de Windows y en módulos aislados que no han pasado por sanitizadores.

## 4. Lo que esta versión añade

Comprobado en el código del original y en los manuales y el código de FATX. Entre paréntesis, quién más lo tiene.

- **Abrir memorias USB, unidades de memoria y discos de kit** (FATX también; el original no los abre).
- **Probar cambios** con revisión (`diff list`), aplicación detrás de una copia verificada y reanudable (`diff apply`), y
  descarte (`diff discard`), con identidad del disco que no depende del puerto ni del adaptador (FATX tiene `--diff`, pero
  no encontré nada para revisar ni aplicar el archivo; el original no tiene nada de esto).
- **Reparación con rescate**: marcar entradas imposibles, terminar carpetas de más de 4096 entradas, sacar una carpeta
  ilegible conservando todo lo que había en `lost_found` y dejar una nota; con pruebas de daños al azar (FATX también
  repara, pero su manual no dice qué; el `fsck --fix` del original solo libera clústeres huérfanos).
- **Recuperar borrados con niveles de confianza** y un informe por archivo, sin escribir nunca en el disco (FATX recupera,
  sin niveles; el original no recupera).
- **Copias de seguridad que toleran un disco que falla**, marcadas como incompletas, y restauración que se niega a clonar
  una copia incompleta sin que se acepte (ninguno de los otros dos).
- **`get` tolerante a sectores ilegibles**, con el sector pedido una sola vez (ninguno de los otros dos).
- **`put --verify`**, que relee y compara cada archivo con su SHA-256 y revisa el volumen desde cero (ninguno de los otros
  dos).
- **Negarse a escribir en un volumen con errores estructurales**, dejando copiar datos hacia fuera (el original no; en FATX
  no lo comprobé).
- **Todo probado con sectores de 4096** (unidad simulada) y entre adaptadores de 512 y de 4096 (ninguno de los otros dos).
- **Montaje en segundo plano, con propietario, permisos y opciones de FUSE** (FATX también; el original no).
- **Cambiar la etiqueta de un volumen ya formateado** con `label` (FATX también; el original solo la fija al formatear).
- **Una guía de compilación, de la ventana y de la línea de comandos** en español e inglés, y un plan de pruebas físicas
  (ninguno de los otros dos).
- **Fuzzing, integración continua y medición de cobertura** (ninguno de los otros dos; FATX tiene scripts de cobertura y
  de análisis, pero no una configuración de CI en el paquete).

## 5. Funciones aún no implementadas, por proyecto

### FATX: su propio `TODO`

| punto del `TODO` | ¿lo tiene el original? | ¿lo tiene esta versión? |
|---|---|---|
| Escanear todos los bloques en `fsck` para encontrar entradas perdidas | ❌ | ❌ (mueve a `lost_found` las cadenas de clústeres que no son de nadie, pero no busca entradas de directorio sueltas por todo el disco) |
| Paralelizar el escaneo del arranque | ❌ | ❌ (los recorridos son secuenciales) |
| Operaciones por transacciones | ❌ | 🟡 `diff apply` es reanudable y hay pruebas de cortes de luz, pero la escritura normal del volumen no tiene barreras entre datos, FAT y entradas (pendiente) |
| `defrag.fatx` (desfragmentar) | ❌ | ❌ |
| `resize.fatx` (cambiar el tamaño de una partición) | ❌ | ❌ |

### Esta versión: lo que queda de su lista de trabajo

| punto | estado |
|---|---|
| Restaurar borrados en su sitio, y diálogo de recuperación en la ventana | pendiente |
| Salida `--json` para scripts | pendiente |
| `diff undo` (deshacer lo aplicado copiando de vuelta solo lo cambiado) | pendiente |
| API tipada en el núcleo (revisar, aplicar, descartar), para no leer el texto de la CLI | pendiente |
| Ayudante con privilegios (polkit/`pkexec`) para la ventana | pendiente (el grupo y la regla `udev` cubren la necesidad) |
| `diff list` rápido (saltar archivos que no tocan bloques cambiados) | pendiente (hoy lee todo) |
| Recuperación estilo `ddrescue`: mapa para reanudar, reintentos, lectura inversa, más pasadas | parcial (dos pasadas, informe, tope) |
| Orden de escritura del volumen con barreras y bloques de 4096 | pendiente |
| Explorador integrado en la ventana, y `fsck --fix`, `recover`, `get`, `put` en la ventana | pendiente |

### El original: lo que tiene y lo que no

Ya comprobado en su código (antes de esta revisión solo se conocía su README):

- **Tiene:** `list`, `info`, `fsck` (con `--fix`, que libera clústeres huérfanos), `ls`, `get`, `put`, `mkdir`, `rm`, `mv`,
  `format` (con `--label`, `--cluster-size`, `--content-size`), `new-image`, `backup`, `restore` y `mount` (con `--rw`,
  `--letter`, `--folder`, `--hold`, `all`).
- **No tiene:** memorias USB, unidades de memoria ni discos de kit; `--offset` y `--size`; un comando `label`; `--uid`,
  `--gid`, `--mask`, `-o` ni `--background` en el montaje; `--cutname`; el archivo de cambios (`--diff`); `recover`;
  copias ni `get` tolerantes a errores de lectura; reparaciones más allá de liberar clústeres; fuzzing ni integración
  continua.

## 6. Diferencias de formato en disco: free60, FATX y esta versión

Lo que escribe cada programa en el disco no es igual en todo. Esta tabla contrasta tres cosas: lo que dice la wiki de free60,
lo que hace el código de FATX 1.20 y lo que hace esta versión. **Es lectura de código y de una wiki: ninguna de las tres
columnas se comprobó contra un disco real.**

| punto | free60 | FATX 1.20 | esta versión |
|---|---|---|---|
| Mes y día de una fecha | "mismo formato que FAT" (mes 1–12, día 1–31) | guarda mes−1 y día−1 | como FAT |
| Segundos de una hora | "bits 4–0 los segundos", en formato FAT (en FAT, unidades de 2 s; la wiki no lo detalla) | 0–31 tal cual, sin multiplicar | unidades de 2 s, como FAT |
| Qué campo es cuál | `0x34` creación, `0x38` última escritura, `0x3C` último acceso | `0x34` creación, **`0x38` acceso, `0x3C` escritura** | como free60 |
| Tamaño de clúster mínimo | la consola rechaza el volumen si el clúster mide menos de 4 KiB (de 4 KiB a 64 KiB) | su `mkfs` elige clústeres de 512 B a 2 KiB en particiones pequeñas | la CLI solo admite de 4 KiB a 64 KiB; al abrir se acepta cualquier tamaño |
| Caché de sistema de una unidad de memoria | SFCX | la trata como FATX | la trata como FATX (sin probar con una unidad real) |
| FAT de 16 o de 32 bits | 16 bits si `L/spc + 1 < 0xFFF0` | 16 bits si `L/spc < 0xFFF0` (sin el `+1`) | como free60 |
| Tamaño de la FAT y dónde empiezan los datos | `round_up(max_clusters × entrada, 0x1000)` | da el mismo resultado | como free60 |
| Caracteres permitidos en un nombre | letras, dígitos y `$ . _` y espacio observados en discos reales | letras, dígitos, espacio, `!#$%&'()-.@[]^_{}~` y el acento grave | el mismo conjunto que FATX |
| Límites: 42 caracteres de nombre, 240 de ruta, 4096 entradas por carpeta, menos de 4 GiB por archivo | ✅ | solo el de 42 caracteres, que yo viera | ✅ los cuatro |
| Sector de seguridad (`0x2000`): serie, firmware, modelo y sectores | serie `0x0`, firmware `0x14`, modelo `0x1C`, sectores `0x58` | no lo lee | lee serie y sectores; no el firmware ni el modelo |
| Cabecera de `Data0000` en una USB (ID `0x228`, certificado `0x23C`, tamaño `0x240`, velocidades `0x248`/`0x24A`) | ✅ describe todos | ❔ no lo comprobé | lee solo el tamaño |

Qué sacar de esto:

1. **No copiar de FATX el tratamiento de fechas ni el orden de los campos `0x38`/`0x3C`.** En ambos puntos FATX contradice
   a free60, y esta versión sigue a free60. El FATX de SourceForge puede estar equivocado, o la wiki puede estarlo, o la
   consola puede hacer algo distinto a las dos. Lo que lo zanja es comparar las fechas de una memoria USB que formateó y
   llenó una consola real (`ls -l` aquí frente a lo que enseña el panel de la consola).
2. **Tamaño de clúster:** esta versión ya evita el problema; es una razón más para no copiar la elección de clúster de
   `mkfs.fatx` en particiones pequeñas.
3. **Unidades de memoria:** si la caché de sistema es SFCX y no FATX, `format --all` sobre una unidad de memoria estaría
   escribiendo una cabecera `XTAF` donde la consola espera otra cosa. Hay que probarlo con una unidad real o dejar esa
   partición fuera del formateo.

## 7. Lo que no tiene ninguno de los tres, y convendría

Son **propuestas mías**, no compromisos ni cosas que ya estén decididas. Ordenadas por lo que creo que aportan más por el
esfuerzo; ninguna se ha empezado.

| propuesta | para qué serviría | esfuerzo y riesgo |
|---|---|---|
| **Redimensionar y clonar a un disco mayor** (el `resize.fatx` del `TODO` de FATX, pensado como "pasar mi disco a uno más grande") | el uso más pedido de los discos de consola: cambiar a uno más grande sin perder nada | alto; es lo más delicado, hay que mover la FAT y los clústeres. Se apoyaría en el modo de prueba y en la copia verificada |
| **Salida legible por máquinas y una API estable** (`--json` y un módulo tipado) | automatizar, y que la ventana deje de leer el texto de la línea de comandos | medio; es ya un punto de la lista |
| **Mostrar los borrados en el montaje**, como `fusefatx -r`, y **restaurar en su sitio** | ver y recuperar desde cualquier explorador, y recuperar sin pasar por el PC | medio; la restauración en el sitio es la parte arriesgada |
| **Orden de escritura seguro** (barreras entre datos, FAT y entradas) y **registro de operaciones** | que un corte de luz deje clústeres huérfanos y no carpetas dañadas; poder saber qué se hizo | alto; toca el núcleo de escritura |
| **Escáner de entradas perdidas** (el punto del `TODO` de FATX) | recuperar nombres y estructura cuando una carpeta se perdió, sin depender de que el árbol esté sano | medio-alto |
| **Comparar dos discos o imágenes** y **sincronizar solo lo cambiado** | verificar que una copia es igual, o actualizar una unidad desde otra sin copiar todo | medio |
| **Manifiestos de hashes de un árbol** (crear y verificar una lista de SHA-256 de una carpeta del disco) | detectar corrupción silenciosa de juegos y partidas en el tiempo | bajo-medio |
| **Mostrar más datos del disco en `info`**: modelo y firmware (sector de seguridad) y, en una USB, el ID del dispositivo, quién la configuró (consola o Microsoft) y las velocidades | identificar un disco o una imagen sin abrir la consola; todo de solo lectura | bajo; los desplazamientos están en free60 |
| **Reconocer el contenido** (nombre del juego por su Title ID, paquetes STFS: título, tipo, tamaño, miniatura) | que la gente vea "Halo 3" y no `4D5307E6`; seleccionar qué copiar o borrar | medio; hay que leer el formato de los paquetes, sin código de terceros |
| **Salud del disco** (lectura de SMART y aviso antes de operar sobre un disco que falla) | decidir hacer la copia tolerante antes de que sea tarde | bajo-medio; depende del sistema y del adaptador |
| **Paquetes e instaladores del sistema** (AUR, `.deb`, instalador de Windows y binarios firmados; este fork ya tiene integración continua, archivos de Release para seis destinos y sumas SHA-256) | que no haya que compilar para usarlo | bajo, pero constante |
| **Traducción de la interfaz** (la ventana solo está en inglés) | llegar a más gente | bajo-medio |
| **Escaneo paralelo** (el punto del `TODO` de FATX) | discos grandes con muchas carpetas | medio |
| **Desfragmentar** (el `defrag.fatx` del `TODO`) | mejorar los tiempos de lectura en discos muy usados | alto; poco beneficio en discos modernos |

## 8. Qué usar para cada cosa

| si quieres... | usa |
|---|---|
| copiar juegos a un disco y asegurarte de que llegaron | esta versión (`put --verify`) o el original |
| trabajar con una memoria USB, una unidad de memoria o un disco de kit | esta versión o FATX (el original no los abre) |
| probar un cambio antes de escribirlo en el disco real | esta versión (`--diff`, `diff list`, `diff apply`) |
| sacar tus datos de un disco que falla | esta versión (`backup --tolerate-read-errors`, `get --tolerate-read-errors`) |
| reparar un volumen dañado | esta versión (`fsck --fix`) o FATX (`fsck.fatx`); en un disco real, copia primero |
| recuperar un archivo que borraste | esta versión (`recover --extract`, con niveles de confianza) o FATX (`unrm.fatx`, también en el sitio); y si necesitas verlos en el explorador, `fusefatx -r` |
| montar en Linux solo con la línea de comandos y sin más | FATX (`fusefatx`) o esta versión (`mount`) |
| una ventana en Windows | esta versión o el original |
| formatear o crear una imagen para practicar | cualquiera de los tres |

Todo lo que modifique un disco real: copia de seguridad antes, y mejor ensayarlo con `--diff` o con una imagen. Esta versión
no se probó en esta revisión con ningún disco real.
