# Comparativa: FATX · freeXplorer-rs original · esta versión

Tres herramientas para trabajar con los discos de la Xbox 360 (FATX/XTAF) desde un PC, puestas lado a lado: qué hace
cada una, cómo lo hace, qué le falta, y qué no tiene ninguna.

- **FATX** es el proyecto de SourceForge de Christophe Duverger, versión 1.20 (4 de noviembre de 2026).
- **freeXplorer-rs original** es el repositorio de GitHub `AlvaroEPena/freeXplorer-rs` tal como está publicado.
- **Esta versión** es la que sale de este trabajo: la fase 4 con todo lo hecho hasta ahora (ver
  [CHANGES_REVIEW.md](../../CHANGES_REVIEW.md)).

## Cómo leer esto, y de dónde sale cada dato

| símbolo | significa |
|---|---|
| ✅ | lo tiene |
| 🟡 | lo tiene a medias o con limitaciones que se explican |
| ❌ | no lo tiene |
| ❔ | **no está documentado** o no pude comprobarlo. No quiere decir que no exista |

- **FATX:** leí su `README`, `TODO`, `BUGS`, `ChangeLog` y las páginas de manual de sus seis comandos (`fatx`, `fusefatx`,
  `mkfs.fatx`, `fsck.fatx`, `label.fatx`, `unrm.fatx`), y miré la lista de archivos del código y de las pruebas. **No lo
  compilé ni lo ejecuté.** Lo que dice cada columna sobre FATX es lo que sus manuales afirman.
- **Original:** solo conozco su `README.md` público (copia guardada el 1 de noviembre de 2026, 4 commits). Todo lo que ese
  README no menciona lo marco ❔, porque el programa puede tener comandos que no documenta.
- **Esta versión:** todo lo que pongo ✅ se comprobó con pruebas automáticas o ejecutando el programa. **Nada se probó con un
  disco real en esta revisión**; lo que el autor afirma haber probado en hardware (README) lo cito como suyo.

## En una frase cada uno

- **FATX** es la herramienta de Linux de línea de comandos: montar con FUSE, formatear, etiquetar, comprobar y reparar, y
  recuperar borrados, con un buen trabajo de calidad de código (pruebas, sanitizadores, valgrind). No tiene ventana, ni
  copias de seguridad, ni soporte documentado para Windows o macOS.
- **freeXplorer-rs original** es la alternativa multiplataforma con ventana: montar, formatear, copias de seguridad y
  restauración, comprobar y copiar archivos, en Windows y Linux, sin instalador.
- **Esta versión** parte del original y añade lo que cada uno de los otros dos tiene en su especialidad (reparar, recuperar
  borrados, probar cambios antes de escribirlos) más protecciones nuevas, y deja anotado lo que aún falta.

## 1. Identidad

| | FATX 1.20 | freeXplorer-rs original | Esta versión |
|---|---|---|---|
| Autor / origen | Christophe Duverger (SourceForge) | AlvaroEPena (GitHub) | partiendo del original (AlvaroEPena) |
| Lenguaje | C++ (C++26, CMake) | Rust | Rust |
| Licencia | GPL-3.0 | GPL-3.0 | GPL-3.0 |
| Interfaz | solo línea de comandos (5 programas + `fatx` que los agrupa) | ventana (egui) y línea de comandos (`freexplorer-rs`) | ventana y línea de comandos |
| Instalación | compilar con CMake; `INSTALL` y paquetes de manual | un ejecutable por programa, sin instalador | igual; con guía de instalación por sistema |
| Sistemas | Linux con FUSE 3 (usa `FindFUSE3.cmake`); Windows y macOS ❔ | Windows y Linux; macOS escrito pero sin ejecutar | Windows y Linux; macOS escrito pero sin ejecutar (igual que el original) |
| Montaje | FUSE | WinFsp (Windows), FUSE (Linux), macFUSE (macOS) | igual que el original |
| Documentación | `README`, `INSTALL`, 6 páginas de manual | `README` | `README`, guías de CLI, ventana y compilación, 2 páginas de manual, plan de pruebas físicas, registro de cambios, y todo en español e inglés |

## 2. Qué hace cada uno, área por área

### Qué puede abrir

| | FATX | Original | Esta versión |
|---|---|---|---|
| Disco duro de consola | ✅ (`--table hd`, por defecto) | ✅ | ✅ |
| Imagen de disco o de una partición | ✅ (archivo normal, `--table file`) | ✅ | ✅ |
| Memoria USB que preparó la consola | ✅ (`--table usb`; arreglado en 1.17) | ❔ | ✅ (carpeta `Xbox360` con los `Data0000...`) |
| Unidad de memoria (MU) | ✅ (`--table mu`) | ❔ | ✅ (reconocida; sin probar con una real) |
| Disco de kit de desarrollo | ✅ (`--table kit`) | ❔ | ✅ (reconocido; sin probar con uno real) |
| Forzar desplazamiento y tamaño | ✅ (`--offset`, `--size`) | ❔ | ✅ (`--offset`, `--size`) |
| Nombres de partición | `sc gc se1 se2 xdv x1 x2` | `content compat sysext sysext2` | los dos juegos de nombres (`sc gc se1 se2 xdv x1 x2` y `content compat sysext sysext2 syscache gamecache dashboard`) |
| Disco con sectores de 4096 bytes | ❔ | ❔ | ✅ probado con una unidad simulada (formato, copia, respaldo, cambios de prueba, `put` y `get` de la CLI) |

### Archivos

| | FATX | Original | Esta versión |
|---|---|---|---|
| Listar | por el montaje | ✅ `ls` | ✅ `ls`, con `-l` |
| Copiar del disco al PC | por el montaje | ✅ `get` | ✅ `get`; salta carpetas dañadas que dan vueltas; modo tolerante con informe de sectores ilegibles |
| Copiar del PC al disco | por el montaje | ✅ `put` | ✅ `put`; `--dry-run`, y `--verify` que relee y compara SHA-256 |
| Crear carpeta, borrar, mover | por el montaje | ❔ | ✅ `mkdir`, `rm -r`, `mv` |
| Nombres de más de 42 caracteres | ✅ `--cutname` (trunca; puede repetir nombres) | ❔ | ✅ `--cutname` (acorta con un código del nombre completo, para que no se repitan) |
| Enlaces simbólicos del PC | ❔ | ❔ | se saltan y se cuentan como fallo, nunca se siguen |

### Montaje

| | FATX | Original | Esta versión |
|---|---|---|---|
| Solo lectura | ✅ `-t` | ✅ (por defecto) | ✅ (por defecto) |
| Lectura y escritura | ✅ | ✅ `--rw` | ✅ `--rw` |
| Letra de unidad (Windows) | — | ✅ `--letter` | ✅ `--letter` |
| Carpeta de montaje (Linux/macOS) | ✅ | ✅ | ✅ `--folder` (con comprobaciones de que se puede usar) |
| Propietario y permisos | ✅ `--uid --gid --mask` | ❔ | ✅ `--uid --gid --mask` |
| Opciones de FUSE (`-o`) | ✅ | ❔ | ✅ |
| Segundo plano | ✅ (por defecto se separa; `-f` lo evita) | ❔ | ✅ `--background` con `--log` |
| Desmontar solo pasado un tiempo | ❌ | ✅ `--hold` | ✅ `--hold` |
| Probar cambios sin escribir en el disco | ✅ `--diff` | ❔ | ✅ `--diff`, y la ventana tiene modo de prueba |
| **Ver archivos borrados dentro del montaje** | ✅ `fusefatx -r` | ❌ | ❌ (ver las brechas, más abajo) |

### Formatear

| | FATX | Original | Esta versión |
|---|---|---|---|
| Crear un sistema de archivos | ✅ `mkfs.fatx` | ✅ `format` | ✅ `format` |
| Elegir partición | ✅ `-p` | ✅ `--partitions` | ✅ `--partitions` |
| Disco entero como consola (todas las particiones) | 🟡 (por partición) | ✅ `--all` | ✅ `--all` |
| Solo la partición de compatibilidad Xbox 1 | ✅ `-p x1` | ✅ `--partitions compat` | ✅ |
| Tamaño de clúster | ✅ `-c` | ❔ | ✅ `--cluster-size` |
| Etiqueta | ✅ `-l` | ❔ | ✅ `--label` |
| Limitar el tamaño de Content | ❔ | ❔ | ✅ `--content-size` |
| Ensayo sin escribir | ✅ `-t` | ✅ `--dry-run` | ✅ `--dry-run` |
| Preguntas / automático | `-a`, `-n`, `-y` | pide escribir `disk N`; `--confirm` | pide escribir `disk N` o `yes`; `--confirm`, `--yes` |
| Imagen vacía para practicar | ❔ | ✅ `new-image` | ✅ `new-image` |

### Etiqueta del volumen

| | FATX | Original | Esta versión |
|---|---|---|---|
| Ver y cambiar | ✅ `label.fatx` | ❔ | ✅ `label` (y botón en la ventana) |

### Copias de seguridad

| | FATX | Original | Esta versión |
|---|---|---|---|
| Copia completa a un archivo | ❌ | ✅ `backup` | ✅ `backup` |
| Suma de comprobación y verificación | ❌ | ✅ `.sha256`, comprobada al restaurar | ✅ igual, y relee la copia tras vaciar la caché del sistema |
| No guarda las partes vacías | ❌ | ✅ | ✅ (`--no-sparse` para guardarlas) |
| Restaurar a otro disco | ❌ | ✅ `restore`, `--keep-header` | ✅ igual, y comprueba el tamaño del destino |
| Disco que falla: seguir y avisar | ❌ | ❔ | ✅ `--tolerate-read-errors` en dos pasadas, informe de sectores ilegibles, copia marcada como incompleta, tope de lo ilegible |
| Entre unidades de 512 y de 4096 | ❔ | ❔ | ✅ probado en los dos sentidos |

### Comprobar y reparar

| | FATX | Original | Esta versión |
|---|---|---|---|
| Comprobar sin cambiar nada | ✅ `fsck.fatx -t` | ✅ `fsck` | ✅ `fsck` |
| Reparar | ✅ `fsck.fatx` (corrige lo que encuentra; el manual no lista qué) | ❔ (no documenta reparar) | ✅ `fsck --fix`, preguntando cada reparación |
| Modo automático | ✅ `-a` | ❔ | ✅ `--auto` (solo lo que no pierde nada); `--yes`; `--no` |
| Cadenas rotas, tamaños, clústeres compartidos | ✅ (en general) | ❔ | ✅ cortar, fijar tamaño, copia propia, vaciar |
| Clústeres que no son de nadie | 🟡 `unrm.fatx` recupera cadenas perdidas de la FAT (`--nofat` lo desactiva); el `TODO` de FATX dice que `fsck` aún no escanea todos los bloques para encontrar entradas perdidas | ❔ | ✅ se mueven a `lost_found` como `FILE000`...; liberarlos es una opción aparte y nunca automática |
| Carpeta ilegible (entradas con nombre imposible) | ❔ | ❔ | ✅ marcar las entradas como borradas |
| Carpeta ilegible que no se salva | ❔ | ❔ | ✅ sacarla del árbol conservando sus clústeres y una nota en `lost_found/README.txt` |
| Carpeta con más de 4096 entradas | ❔ | ❔ | ✅ terminarla tras las 4096 que lee la consola |
| Desactivar la comprobación de la FAT | ✅ `-f` | ❔ | ❌ |
| Pruebas de reparación con daños al azar | ❔ | ❔ | ✅ hasta 20.000 volúmenes dañados por prueba |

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
| Archivo de cambios aparte (`--diff`) | ✅ en todos sus programas (el disco no se toca) | ❔ | ✅ en todos los comandos |
| Ver qué cambiaría | ❔ (el manual no describe cómo revisarlo) | ❔ | ✅ `diff list` (añadido, cambiado, quitado) |
| Aplicarlo al disco | ❔ | ❔ | ✅ `diff apply`, tras una copia verificada de todo el disco; se puede reanudar si se corta |
| Descartarlo | ❔ | ❔ | ✅ `diff discard` |
| Sirve para el mismo disco por otro puerto o adaptador (512/4096) | ❔ | ❔ | ✅ |
| Deshacer lo aplicado | ❔ | ❔ | ❌ (pendiente) |

### Seguridad

| | FATX | Original | Esta versión |
|---|---|---|---|
| Se niega a escribir en el disco del sistema o con volúmenes montados | ❔ | ✅ (`--allow-pc-disk` lo salta) | ✅ igual |
| Hay que escribir el nombre del disco para borrar | ❔ | ✅ | ✅ |
| Se niega a escribir en un volumen con errores estructurales | ❔ | ❔ | ✅ (copiar datos fuera sigue permitido) |
| Códigos de salida | suma de condiciones (0, 8, 16, y los de FUSE) | ❔ | 0, 1, 2 y 130 |

### Calidad del código y de las pruebas

| | FATX | Original | Esta versión |
|---|---|---|---|
| Pruebas | ✅ unitarias e integración (`tests/`: contexto, dispositivo, mapa de disco, entradas, partición, FUSE...) | ✅ (`cargo test` en el README; cuántas ❔) | ✅ 526 (núcleo 323, CLI 96, montaje 31, plataforma 30, ventana 46) |
| Análisis de memoria y concurrencia | ✅ cobertura, código muerto, sanitizadores, memcheck, helgrind, drd | n.a. (Rust) | n.a. (Rust, y sin `unsafe` en Linux y macOS: lo exige el compilador; en Windows quedan 10 expresiones FFI `unsafe` explícitas, aisladas) |
| Fuzzing | ❔ | ❔ | ✅ `cargo-fuzz`: escáner, volumen (con reparación), lector de cambios y de preferencias; encontró y corrigió un bucle real |
| Disco que falla / corte de luz simulados | ❔ | ❔ | ✅ |
| Sectores de 4096 simulados | ❔ | ❔ | ✅ |
| Probado en hardware real | ❔ | lo afirma el autor, en parte (ver su README) | lo afirma el autor, en parte; **esta revisión no probó nada en hardware** |

## 3. Lo que FATX hace y esta versión aún no

Brechas honestas, para no dar por hecho que esta versión lo cubre todo:

1. **Ver los archivos borrados dentro del montaje** (`fusefatx -r`): los borrados aparecen en una carpeta, de solo lectura,
   y se copian con el explorador de archivos. Aquí `recover` los lista y los extrae, pero el montaje no los muestra.
2. **Restaurar un borrado en su sitio**, dentro del volumen (`unrm.fatx` sin `--local`). Aquí solo se extraen al PC.
3. **Elegir por línea de comandos cómo se recupera** (`--nodate`: no dar preferencia a las fechas; `--nofat`: no recuperar
   cadenas perdidas). Aquí hay `--no-leaked-chains` pero no el control de fechas.
4. **Desactivar la comprobación de la FAT** en `fsck` (`-f`), útil si la FAT es lo que está dañado y se quiere ver el resto.
5. **Responder `sí` a todo de una vez en el formateo** (`mkfs -y`) y `no` a todo (`-n`): aquí hay `--yes` y la confirmación
   escrita, pero no el `-n`.
6. **Código de salida compuesto** por sumas (8 operativo, 16 uso), que permite distinguir causas en un guion.
7. **Revisión de calidad de memoria** (valgrind, helgrind, drd, sanitizadores). En Rust casi todo no aplica: esta versión no
   tiene código `unsafe` en Linux y macOS. En Windows quedan 10 expresiones FFI `unsafe` explícitas en módulos aislados que no han pasado por
   sanitizadores.

## 4. Lo que esta versión hace y los otros dos no documentan

- **Probar cambios** con revisión (`diff list`), aplicación detrás de una copia verificada y reanudable (`diff apply`), y
  descarte (`diff discard`), con identidad del disco que no depende del puerto ni del adaptador.
- **Reparación con rescate**: marcar entradas imposibles, terminar carpetas de más de 4096 entradas, sacar una carpeta
  ilegible conservando todo lo que había en `lost_found` y dejar una nota; con pruebas de daños al azar.
- **Recuperar borrados con niveles de confianza** y un informe por archivo, sin escribir nunca en el disco.
- **Copias de seguridad que toleran un disco que falla**, marcadas como incompletas, y restauración que se niega a clonar
  una copia incompleta sin que se acepte.
- **`get` tolerante a sectores ilegibles**, con el sector pedido una sola vez.
- **`put --verify`**, que relee y compara cada archivo con su SHA-256 y revisa el volumen desde cero.
- **Todo probado con sectores de 4096** (unidad simulada) y entre adaptadores de 512 y de 4096.
- **Una guía de compilación, de la ventana y de la línea de comandos** en español e inglés, y un plan de pruebas físicas.
- **Fuzzing** y pruebas de daños al azar.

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

### El original: lo que su README no menciona

Marcado ❔ en las tablas porque no está documentado, no porque se sepa que falte: `mkdir`, `rm`, `mv`, `label`, reparación en
`fsck`, recuperación de borrados, archivo de cambios, copia tolerante a errores de lectura y comprobación de escritura.

## 6. Lo que no tiene ninguno de los tres, y convendría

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
| **Reconocer el contenido** (nombre del juego por su Title ID, paquetes STFS: título, tipo, tamaño, miniatura) | que la gente vea "Halo 3" y no `4D5307E6`; seleccionar qué copiar o borrar | medio; hay que leer el formato de los paquetes, sin código de terceros |
| **Salud del disco** (lectura de SMART y aviso antes de operar sobre un disco que falla) | decidir hacer la copia tolerante antes de que sea tarde | bajo-medio; depende del sistema y del adaptador |
| **Paquetes e instaladores del sistema** (AUR, `.deb`, instalador de Windows y binarios firmados; este fork ya tiene integración continua, archivos de Release para seis destinos y sumas SHA-256) | que no haya que compilar para usarlo | bajo, pero constante |
| **Traducción de la interfaz** (la ventana solo está en inglés) | llegar a más gente | bajo-medio |
| **Escaneo paralelo** (el punto del `TODO` de FATX) | discos grandes con muchas carpetas | medio |
| **Desfragmentar** (el `defrag.fatx` del `TODO`) | mejorar los tiempos de lectura en discos muy usados | alto; poco beneficio en discos modernos |

## 7. Qué usar para cada cosa

| si quieres... | usa |
|---|---|
| copiar juegos a un disco y asegurarte de que llegaron | esta versión (`put --verify`) o el original |
| probar un cambio antes de escribirlo en el disco real | esta versión (`--diff`, `diff list`, `diff apply`) |
| sacar tus datos de un disco que falla | esta versión (`backup --tolerate-read-errors`, `get --tolerate-read-errors`) |
| reparar un volumen dañado | esta versión (`fsck --fix`) o FATX (`fsck.fatx`); en un disco real, copia primero |
| recuperar un archivo que borraste | esta versión (`recover --extract`, con niveles de confianza) o FATX (`unrm.fatx`, también en el sitio); y si necesitas verlos en el explorador, `fusefatx -r` |
| montar en Linux solo con la línea de comandos y sin más | FATX (`fusefatx`) o esta versión (`mount`) |
| una ventana en Windows | esta versión o el original |
| formatear o crear una imagen para practicar | cualquiera de los tres |

Todo lo que modifique un disco real: copia de seguridad antes, y mejor ensayarlo con `--diff` o con una imagen. Esta versión
no se probó en esta revisión con ningún disco real.
