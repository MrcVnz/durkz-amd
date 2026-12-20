# V3.0 · T2 CPU y FG: notas

Rama `feat/v30-t2-cpu` (base 1831aa59). Nada medido en partida: son cambios de código con tests
unitarios. Hay que medirlos en coche (5 min, `BOGDY_FRAME_BREAKDOWN=1`) contra V2.7 DEFINITIVA.

Un solo interruptor elige el nivel: `BOGDY_CPU_PROFILE=safe` (candidata A) o
`BOGDY_CPU_PROFILE=aggressive` (candidatas B y C). Desde la V3.0 definitiva, sin poner = aggressive:
la candidata C (aggressive con el núcleo de memoria antiguo) ganó a V2.7 en las pruebas del 20-12. El interruptor propio de cada cambio, si está puesto
(`1/on/true/yes` o `0/off/false/no`), siempre gana al perfil. Ningún interruptor nuevo invalida la
caché de pipelines (están en `RUNTIME_ONLY` de `pipeline/manifest.rs`).

## SEGURO (encendido de serie: candidata A)

| Cambio | Interruptor (defecto) | Línea en el log |
|---|---|---|
| Consumir el waitable object de la swap chain de AMD (FidelityFX-SDK #206): se toma el handle una vez al crearla y tras cada Present se vacía sin esperar (máx. 8 señales). El hilo `waitableSignalThread` de AMD ya no gira al 100 % de un núcleo. El ritmo no cambia: nunca se bloquea. | `BOGDY_FG_WAITABLE_DRAIN` (on) | "AMD's swap chain's waitable object is taken after every present" y cada 5 s "signals a frame ... taken" |
| Camino corto para listas que solo llevan barreras (~420 por frame): pliega sus barreras en el preludio en el mismo sitio que el camino largo y se salta `run_deferred`, `prelude_fills` y demás. Solo AMD, nunca en build de diagnóstico. Test de equivalencia: 3.000 envíos simulados × (fold on/off) × (short path on/off) dan los mismos preludios, envíos y grupos. | `BOGDY_BARRIER_LIST_FAST` (on) | arranque "lists with only title barriers fold them on the barrier path"; línea de frame "... on the barrier path" |
| SipHash → `FastMap` en el envío: `Batch::index` (~14.000 búsquedas/frame), plan de copias `PLANNED` y `clean_spans` de cada copia (se consulta en cada refresco). Sin cambio de comportamiento (ningún recorrido depende del orden). | sin interruptor (estructura de datos) | — |
| Contar allocs por frame (asignador global del binario de release envuelto en `Tally`; apagado cuesta una carga relajada). | `BOGDY_ALLOC_COUNT` (off, solo log) | "allocations: N a frame, X KB a frame" |
| Cifras de mimalloc al terminar la partida (`mi_process_info`; con `BOGDY_MIMALLOC_STATS=1` las estadísticas completas). Se llama desde `exitreport::line` (el juego acaba con TerminateProcess). | `BOGDY_ALLOC_END_STATS` (on, solo log), `BOGDY_MIMALLOC_STATS` (off) | "allocator at the end of the run: mimalloc: ..." |

## AGRESIVO (apagado en A; encendido con `BOGDY_CPU_PROFILE=aggressive`: candidata B)

| Cambio | Interruptor | Línea en el log |
|---|---|---|
| FG en hilo aparte (solo con la swap chain de AMD): en el hilo del Present del juego queda solo la copia de su imagen y planos a los nuestros (ordenada antes de sus listas siguientes en la misma cola). La lista de FidelityFX (configure/prepare/dispatch), la lista que pone la imagen en el buffer de AMD y el `Present` de AMD (que frena por el ritmo) pasan a `bogdy-fg-worker`. El siguiente Present del juego, un resize o un cambio de FG esperan a que el hilo termine todo lo anterior: el orden de FidelityFX (configure → present → configure) se mantiene en un solo hilo. Si la generación falla en el hilo, se muestra nuestra copia con los planos (lo mismo que mostraría el juego). | `BOGDY_FG_WORKER` | arranque "... on bogdy-fg-worker (BOGDY_FG_WORKER)"; cada 5 s "bogdy-fg-worker ran N jobs a frame; the title's presents waited X ms" |
| `BOGDY_SUBMIT_AHEAD`: revisión estática de `submitahead.rs` y de la entrada en `queue.rs::execute` (orden FIFO entre colas, contadores sin cerrojo con su test, drenajes en PresentX, Release final de cola, SetEventOnCompletion sin evento y cola nula). No encontré fallo de orden; `submit_cut` no lo revisé línea a línea. Nunca ha corrido en una partida del usuario y una build antigua se colgó una vez: por eso no va de serie. | `BOGDY_SUBMIT_AHEAD` | "submit ahead (BOGDY_SUBMIT_AHEAD=1, or the aggressive CPU profile)" + línea por frame |
| Tope de hilos adaptativo: nuevo valor `BOGDY_THREAD_CAP=auto` (tope = núcleos físicos, solo en CPUs de 6 núcleos o menos). Sin poner, el perfil agresivo lo lee como `auto`. En el 3600X: descompresión dstorage 12 → 6, pipelines 12 → 6, traductores 6 y subrender 6 igual. Un `BOGDY_DSTORAGE_WORKERS` / `BOGDY_PIPELINE_WORKERS` puesto a mano no se toca. | `BOGDY_THREAD_CAP` (`auto`/`1`/número/`0`) | "threads: pools are held to 6 threads each (... by_profile=true)" |

## No hecho (y por qué)

- **Sacar `thin_wait` (queue.rs:803) del hilo del juego.** `thin_submitted` devuelve las listas
  nuestras ya traducidas y todo lo que viene después (`submit_cut`, `detach`) lee esas listas y
  los objetos de lista del juego, que el juego puede reiniciar en cuanto vuelve
  `ExecuteCommandLists`. Moverlo exige que la tarea de submit-ahead se lleve los `Recording` y
  haga ahí el detach: es cambiar el contrato de vida de las listas (riesgo medio-alto, audit H2).
  No cabe con garantías en esta ronda sin poder probar en partida.
- **DSTORAGE_WORKERS=6 de serie en A.** El propio código recuerda que el tope de 2 dejó llegar
  tarde texturas y piezas del mundo en 6C/12T. 6 es tres veces más que aquel tope, pero no está
  medido: queda en B (vía `THREAD_CAP=auto`). Árboles nítidos = requisito duro: vigilar
  `mips read_again` y si los árboles llegan tarde en B.

## Riesgos a vigilar en la prueba

- B / `BOGDY_FG_WORKER`: un frame más de cola (el juego sigue mientras AMD presenta), hilo nuevo.
  Si FidelityFX exige el mismo hilo para `pause` (configure off) que para el resto, podría avisar
  al cambiar la FG. Mirar "could not be told to stop generating" y "frames it could not show".
- B / `BOGDY_SUBMIT_AHEAD`: cuelgues (`hitch:` largos, juego congelado).
- B / `THREAD_CAP=auto`: tirones de compilación de pipelines en zonas nuevas, árboles tarde.
- A / waitable: si la DLL de AMD no da handle, sale "has no waitable object to take" y no cambia
  nada.

## Para T5 (fuente única)

Añadir a la tabla SETTINGS (launcher, F10, F2): `BOGDY_CPU_PROFILE` (safe/aggressive) como mando
principal; el resto son interruptores de prueba.
