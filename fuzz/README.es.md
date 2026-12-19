# Fuzzing

[English](README.md) · **Español**

Son objetivos de `cargo-fuzz` para las partes del programa que leen lo que escribió otra persona, o lo que contiene un disco
dañado. Una entrada mala ahí nunca debe provocar un pánico, un cuelgue ni quedarse sin memoria. Cuatro de ellos son lo que el
programa menos se fía:

| objetivo | qué le da | qué ejercita |
|---|---|---|
| `partition_scan` | un disco cuyos primeros bytes, o los sitios donde un disco de Xbox 360, un disco USB, una unidad de memoria y un disco de kit de desarrollo guardan sus cabeceras, son la entrada | el escáner que dice qué es un disco, y abrir cada partición que encuentra |
| `volume_open` | un volumen FATX que es la entrada | abrirlo, recorrerlo y leer lo que hay, `check`, buscar archivos borrados y `repair` con todas las respuestas que sí salvo liberar clústeres sueltos (escribe, en una copia en memoria) |
| `fxdiff_reader` | un archivo de cambios que es la entrada, para un disco que siempre es el mismo | abrirlo de solo lectura y para escribir, leer a través de él y aplicarlo |
| `preferences` | el archivo de ajustes de la ventana | el propio lector (el archivo se incluye, no se copia), y que lo que escribe lo vuelve a leer igual |

## Cómo ejecutarlo

`cargo-fuzz` quiere un compilador nocturno (nightly). Uno estable también sirve si se le dice que puede:

```
cargo install cargo-fuzz
cd fuzz
export RUSTC_BOOTSTRAP=1
cargo fuzz run volume_open -s none corpus/volume_open seeds/volume_open -- -timeout=10 -max_len=600000
```

`-s none` deja fuera los sanitizadores, que a este programa le sirven poco: es Rust, con unos pocos bloques `unsafe` para
llamadas al sistema y las bibliotecas de montaje que estos objetivos no alcanzan, y lo que se busca son pánicos, desbordamientos
(los objetivos se compilan con comprobación de desbordamiento), cuelgues y memoria que crece. `corpus/` es donde va lo que
encuentra el fuzzer (no se conserva), y `seeds/` es de donde parte. Las semillas las hace `cargo run --example make_seeds`:
volúmenes con carpetas, archivos borrados, una cadena suelta y carpetas ilegibles, archivos de cambios y ajustes. Toda entrada
que alguna vez hizo fallar un objetivo se queda en `seeds/` como regresión, como `seeds/volume_open/regression_folder_loop.bin`.

Un archivo que hizo fallar un objetivo lo guarda `cargo fuzz` en `artifacts/<objetivo>/`. Vuelve a ejecutarlo con
`cargo fuzz run <objetivo> artifacts/<objetivo>/<archivo>`.

## Qué ha encontrado

- `volume_open`: `find_deleted` no terminaba en un volumen donde la entrada de una carpeta apunta al clúster de una carpeta que
  ya se había mirado. Entraba en la misma carpeta una y otra vez, cada vez con nodos nuevos. Ahora mira una carpeta una sola vez y
  lo dice en sus notas.
- El mismo bucle, que se encontró después leyendo el código y no con el fuzzer, estaba en `get` (creaba unas 2000 carpetas
  anidadas en el PC), `rm -r`, `diff list` y en la comprobación de longitud de ruta al mover. Los cuatro están protegidos ahora.

## Qué no puede alcanzar

Un archivo de cambios tiene un SHA-256 en su cabecera y en cada registro, que un fuzzer no puede adivinar, así que
`fxdiff_reader` solo pasa de las comprobaciones de la cabecera a través de las semillas y de lo que se puede hacer con ellas, y
los registros posteriores a un byte cambiado se rechazan como dañados. Lo que hay después de esas comprobaciones lo cubren las
pruebas de `fx-core`.
