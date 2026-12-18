# Cambios

## 0.10.4

- **Búsqueda automática de actualizaciones** al abrir Transcriptor. Es silenciosa: si no hay nada nuevo (o no hay
  conexión) no se muestra nada. Solo si hay una versión más reciente aparece una franja arriba con «Ver
  actualización» y «Más tarde». En Ajustes → General la nota «Última búsqueda» se actualiza en cada búsqueda e indica
  si fue automática.
- **Búsqueda de texto del Asistente de IA más cómoda.** El cuadro de búsqueda del documento ya no se desplaza con el
  texto: queda fijo en una barra encima, así que puedes hacer otra búsqueda sin volver al principio.
- **Búsqueda en «Preguntar sobre esta sesión».** Nuevo cuadro «Buscar en el chat» en la cabecera, también fijo:
  resalta las coincidencias en preguntas y respuestas y salta entre ellas con Intro (Mayús + Intro, hacia atrás).
- Las coincidencias resaltadas ya no se pierden cuando el texto se vuelve a pintar al desplazarte, y mientras el
  asistente está escribiendo una respuesta no se resalta nada hasta que termina.

## 0.10.3

- **Buscar actualizaciones** (Ajustes → General). Compara tu versión con la última publicada en GitHub. Si hay una
  nueva, muestra las novedades y permite descargarla; el instalador se comprueba con su huella SHA-256 antes de
  usarse. «Instalar y reiniciar» cierra Transcriptor, lo actualiza y lo vuelve a abrir. Tus sesiones, ajustes y
  modelos no se tocan. No se comprueba nada por tu cuenta: solo cuando pulsas el botón. No se instala mientras
  grabas o hay una tarea transcribiendo.
- **Etiquetas de la lista de sesiones.** Una sesión revisada a mano (palabras corregidas o líneas eliminadas) lleva
  solo la etiqueta «Modificada», en verde: es una buena señal, no un problema. «Incompleta» queda para las sesiones
  con tramos grabados sin transcribir. El banner dentro de la sesión no cambia.
- Corregido: el tipo de sesión («Reunión», «Aplicación»…) ya no se corta cuando hay etiquetas; si no caben en una
  línea, pasan a la siguiente.

## 0.10.2

- **Quitar partes de una transcripción guardada, de golpe.** En una sesión, «Seleccionar» permite marcar líneas con
  un clic; con Mayús + clic se marcan todas las de en medio (de una línea a otra). También hay «Marcar todas» y
  «Quitar marcas». «Eliminar» borra todas las marcadas con una sola confirmación, y «Unir» las junta en una.
- **Eliminar desde aquí hasta el inicio / hasta el final.** Dos botones nuevos al pasar el ratón sobre cada línea
  (flechas arriba y abajo), y un botón para empezar a marcar desde esa línea. Los tramos «sin transcribir» que
  queden dentro del corte se quitan con él. El audio y las notas no se tocan.
- **Aviso de transcripción modificada.** Al abrir una sesión cuyo texto se ha cambiado a mano aparece un aviso
  (en el mismo banner que «Transcripción incompleta»): «modificada a mano» si solo se han corregido palabras, y
  «modificada e incompleta» si además se han eliminado líneas. En la lista de sesiones aparece la etiqueta
  «Modificada» (y «Incompleta» si se quitaron líneas). No es algo negativo: es el resultado normal de depurar.
- Guardar una línea sin cambiarla ya no cuenta como modificarla. Volver a transcribir la sesión quita las marcas.
- Las líneas eliminadas dejan de aparecer en las búsquedas y en el índice del asistente (se reconstruye solo).
- Las sesiones que ya tenían líneas editadas a mano quedan marcadas como «Modificada» al actualizar.

## 0.10.1

- **Modo compacto** (barra izquierda): oculta el texto y los canales de audio y pasa a la ventana flotante como
  botonera. Desde la botonera, el botón ↶ vuelve a la vista que tenías (texto y canales como estaban) y a la
  ventana principal. La botonera tiene los mismos controles que la ventana flotante: grabar, pausar, parar la
  transcripción, silenciar, marcador y nota.
- **Modo rendimiento ya no es un modo del que entrar y salir**: el botón aplica de una vez los ajustes más ligeros
  (texto oculto y canales ocultos), sin cambiar de ventana. Después puedes cambiarlos como siempre.
- **Marcador rápido y nota en todos los modos**: debajo de la transcripción (en directo, por frases u oculta), en
  la ventana flotante y en la botonera compacta. Los marcadores se guardan como «Marcador rápido».
- **Corregido: la barra de progreso de las tareas.** Actividad mostraba una barra fija; ahora muestra la fase, el
  porcentaje y el tiempo que queda. Y la retranscripción ya no se queda parada mientras busca dónde se habla en
  un audio largo: avanza también en esa fase. Medido con 3 minutos de audio: 46 avances, ninguno de más del 4 %.
- **Memoria de los modelos**: se mide al cargar el modelo y se queda fija (aproximada). Si no se puede medir, no
  se muestra nada en vez de 0. Medido: Whisper small ocupa unos 917 MB de VRAM en la gráfica y 572 MB de RAM en
  el procesador.
- **Actividad muestra el modelo de la grabación en curso.**
- **Al acabar una tarea, su modelo se descarga de memoria** si la siguiente tarea de la cola no lo va a usar,
  igual que pasa al terminar una grabación.

## 0.10.0

Actividad: una cola para todas las transcripciones, siempre visible y bajo tu control.

- **Pantalla Actividad** (en el menú de la izquierda): todo lo que se está transcribiendo, lo que espera su
  turno y el historial de lo terminado, con su resultado. Desde ahí puedes **pausar y reanudar la cola**,
  **reordenar** las tareas (subir, bajar o pasar una la primera), **cancelar** cualquiera y **limpiar** el
  historial. El menú muestra cuántas tareas hay en total y una barra con la que está en marcha.
- **Una cola, de una en una**: importar, volver a transcribir y completar tramos pendientes ya no compiten
  entre sí. Se ponen en cola y se hacen por orden, así el modelo no se carga dos veces. El progreso ya no se
  pierde al cambiar de pantalla: la sesión avisa de que está en cola o transcribiéndose y lleva a Actividad.
- **Pausar libera el equipo**: al pausar, la tarea se detiene entre fragmentos de voz y el modelo sale de la
  memoria. Al reanudar se vuelve a cargar y sigue donde estaba.
- **Grabar con tareas en curso**: la aplicación pregunta antes. Puedes **pausar la cola, grabar y reanudarla
  al terminar** (recomendado), **grabar solo el audio** y que su transcripción entre en la cola al acabar,
  **grabar solo el audio** sin transcribirlo, o **iniciar de todos modos**. Si la grabación usa el mismo
  modelo que la cola, lo reutiliza en lugar de cargarlo otra vez.
- **Modelos en memoria** (en Actividad): los modelos de transcripción y de IA local cargados, con la RAM y la
  memoria de la gráfica que usa cada uno, y un botón para **descargarlos de memoria**. Si un modelo está en uso
  por una tarea, pregunta si pausar la tarea, cancelarla o no hacer nada. Un modelo de transcripción sin usar
  se libera solo a los 5 minutos.
- **La cola se guarda**: si cierras la aplicación con tareas pendientes, al volver a abrirla te pregunta si
  quieres continuar, dejarla en pausa o cancelar los trabajos. Al salir, la tarea en marcha se detiene limpiamente
  y se retoma desde el principio la próxima vez.

## 0.9.4

- **Corregido: los borradores en directo a veces repetían una palabra o frase corta decenas de veces** durante un
  momento (con dos palabras monosílabas, por ejemplo) y luego se corregían. El modelo entraba en bucle con
  fragmentos de audio muy cortos. Ahora se corta el bucle al generarse, se quitan las repeticiones de frases
  cortas y un borrador con más palabras de las que caben en su audio se descarta. La transcripción guardada no
  cambia. Medido con el modelo real: de 68 fragmentos cortos, el modelo grande produjo 2 bucles; con el arreglo
  ninguno llega a pantalla.
- **Asistente IA**: el botón «Ver transcripción» usa el icono de la Biblioteca.

## 0.9.3

- **Tres modos para el texto al grabar**, en la cabecera de la transcripción, en la ventana flotante y en las
  opciones avanzadas: **En directo** (el texto aparece mientras se habla), **Frases** (cada frase aparece
  entera al terminarla) y **Oculto**. «Frases» casi no da trabajo al equipo, porque el modelo deja de calcular
  borradores, y sigue mostrando el texto. Las dos ventanas van a la par, y con «Oculto» la flotante pasa a
  botonera.
- **El asistente inicial elige el modo según el equipo**: «En directo» si la gráfica va sobrada, «Frases» en un
  equipo normal (lo habitual) y «Oculto» solo en equipos muy justos. Se puede cambiar en cualquier momento.
- **Un solo «Importar desde archivo…»** en Grabar: eliges audio, vídeo o transcripción (Teams, Zoom, VTT,
  Word, SRT, TXT o Markdown), y cada uno abre sus propias opciones. Con una transcripción se crea la sesión con
  su texto, y el nombre y la duración salen del archivo.
- **Copiar y exportar el chat**: cada respuesta de la IA (en la Biblioteca y en el chat de cada sesión) tiene
  su botón de copiar, y la conversación entera se puede guardar o copiar en Markdown, texto o JSON, igual que
  los documentos.
- La barra lateral muestra el **número de versión** en lugar del logo y el nombre, que ya están en la barra
  de título.

## 0.9.2

- **Ojo para mostrar u ocultar la transcripción en tiempo real** en la cabecera de la transcripción de Grabar y en
  la ventana flotante. Las dos ventanas van siempre a la par, y ocultarla también ahorra el trabajo del modelo.
- **Ventana flotante compacta**: con el texto oculto (o en modo rendimiento) la ventana flotante se convierte en
  una pequeña botonera con botones más grandes: grabar/detener, tiempo y estado, pausar, parar la transcripción,
  silenciar, marcador, mostrar el texto, volver a la ventana principal y cerrar. Al volver a mostrar el texto
  recupera su tamaño.
- **Un solo botón «Importar audio o vídeo…»**: dentro eliges si se transcribe ahora o solo se guarda el audio,
  además del modelo, el idioma, el nombre, la carpeta, las etiquetas y qué hacer con el audio. Se pueden añadir
  o quitar archivos desde la propia ventana.
- **Grabar**: el desplegable de carpeta ya no desborda ni desplaza la columna, y el selector de etiquetas es el
  mismo que el de la Biblioteca («+ etiqueta», con buscar y crear).

## 0.9.1

Rendimiento para equipos justos.

- **Modo rendimiento** (botón en la barra izquierda): oculta los canales de audio y el texto en vivo, tanto en
  la ventana principal como en la flotante, y el modelo deja de calcular borradores. La grabación y la
  transcripción guardada son exactamente las mismas; el texto completo queda en la Biblioteca.
- **Mostrar el texto mientras se habla** (opciones avanzadas de Grabar, y botón en la ventana flotante): si se
  desactiva, el modelo solo transcribe cada frase terminada, una vez, en lugar de rehacer cada ~1 s la
  frase en curso. Es lo que más trabajo ahorra en un equipo justo, y se puede cambiar durante la grabación
  (la principal y la flotante van a la par).
- **Menos redibujado de la interfaz**: el reloj de la grabación tiene su propio temporizador en lugar de
  redibujar toda la pantalla dos veces por segundo; las líneas ya transcritas no se redibujan cuando llega
  texto nuevo; el estado de la grabación solo se actualiza cuando cambia algo; y las consultas periódicas se
  detienen cuando la ventana está oculta o en la bandeja.
- El botón de la ventana flotante se llama ahora «Modo flotante» para que quepa en una línea.

## 0.9.0

Varias transcripciones por sesión, fusión revisada con IA y una ventana flotante completa.

- **Transcripciones de apoyo**: a una sesión se le pueden añadir otras transcripciones de la misma reunión
  (Teams en VTT o Word, SRT, TXT, Markdown o texto pegado). Se guardan en la nueva pestaña «Transcripciones»,
  aparecen en la búsqueda y la IA de la sesión las usa como apoyo para nombres y términos.
- **Comparar y fusionar**: compara palabra por palabra la transcripción principal con una de apoyo, sin
  distinguir mayúsculas ni puntuación, agrupando los cambios cercanos y separando lo menor (muletillas,
  tildes). En cada diferencia eliges la principal, la de apoyo o lo escribes tú. **«Revisar con IA»**
  propone la versión correcta con su motivo, y tú la aceptas o la cambias. Puede poner además los
  **nombres de los hablantes** de Teams en una grabación que solo tenía «Hablante 1». Nada cambia hasta
  «Aplicar», y la versión anterior se guarda siempre para poder volver a ella.
- **Sesiones sin grabar aquí**: «Nueva» en la Biblioteca crea una sesión para una reunión que no se grabó
  con la aplicación (nombre, fecha, duración, carpeta y etiquetas), vacía o con su transcripción. Después se le
  puede **añadir el audio y transcribirlo**, y el texto que ya tenía se conserva como apoyo.
- **Ventana flotante completa**: grabar, detener, parar y reanudar la transcripción, pausar, silenciar el
  micro y poner marcadores desde la ventana flotante. «Pasar a ventana flotante» oculta la principal en la
  bandeja; el botón ⤢ de la flotante, el icono de la bandeja o su menú («Cambiar entre ventana principal y
  flotante») devuelven a la ventana normal y cierran la flotante.
- **Canales de audio**: los medidores «Tú» y «Los demás» (el volumen de tu micrófono y el del equipo) se
  quedaban quietos al grabar; ahora funcionan. Están **ocultos por defecto** y, mientras lo están, no se
  mide, no se envía y no se dibuja nada. «Ver canales» los muestra. Si no llega sonido por ningún canal en
  los **primeros 20 s** de una grabación (probable dispositivo equivocado) o durante **2 minutos** después,
  aparece un aviso. La detección de eco se calcula dos veces por segundo en vez de en cada bloque de audio.
- **Crear carpetas desde los desplegables**: al configurar la grabación, al importar, en la sesión y en la
  barra de selección de la Biblioteca se puede buscar o crear una carpeta escribiendo su nombre.
- **Progreso en todos los procesos**: transcribir los tramos pendientes tiene ahora previsión, barra de
  progreso y cancelación (lo ya transcrito se conserva). El diálogo de importación permite elegir modelo e
  idioma.

## 0.8.0

Importar y transcribir con control, y previsión de tiempo real.

- **Barra de progreso y previsión** al importar audios y al volver a transcribir una sesión (también un audio ya
  importado). Se ve la fase (leyendo, buscando voz, transcribiendo, guardando), el porcentaje, el tiempo que
  queda y la velocidad. El tiempo se calcula con la **velocidad real medida en tu PC con ese modelo** (se
  guarda y se afina en cada uso); la primera vez es una estimación y se avisa de ello. Antes de empezar se ve
  cuánto durará cada archivo y cuánto tardará.
- **Se puede cancelar** una importación o una retranscripción en cualquier momento. Si se cancela, no queda
  audio huérfano y la transcripción anterior se conserva.
- **Diálogo de importación**: al importar uno o varios archivos eliges el **nombre de cada sesión**, la
  **carpeta**, las **etiquetas** y qué hacer con el audio: **optimizarlo** (formato de Ajustes), **conservar el
  original** tal cual, o **no guardarlo** (solo texto). También al importar solo el audio.
- **Grabar**: por defecto la sesión no tiene carpeta ni etiquetas (la carpeta ya no se recuerda de una grabación a
  otra); puedes elegir carpeta y etiquetas antes de empezar.
- La duración de los archivos se lee de sus cabeceras, sin decodificarlos, para que la previsión sea inmediata.

## 0.7.0

Configuración guiada, asistente de IA probado de verdad y consultas guardadas.

- **Asistente de configuración**: al abrir la aplicación por primera vez, pregunta cómo quieres la transcripción
  (rápida, equilibrada o máxima calidad) y dónde quieres la IA (en este equipo, en la nube, Ollama/LM Studio o
  ninguna). Según tu PC (procesador, memoria y gráfica) propone qué instalar, te dice cuánto se descarga, lo
  descarga y lo deja configurado. Se puede **volver a abrir en Ajustes → General → Asistente de configuración**.
- **El modelo de IA se prueba con una consulta real** al guardar un perfil, y con el botón «Probar el modelo»:
  se manda una pregunta mínima con el modelo, la temperatura y el límite configurados. Si un modelo en la nube solo
  admite temperatura 1 (como los modelos de razonamiento de OpenAI), se avisa en el momento y un botón la cambia a
  1.0 y vuelve a probar, en vez de descubrirlo al pedir un resumen.
- **Valores por defecto para la nube**: al elegir OpenAI, Anthropic, Gemini, Groq u OpenRouter, la temperatura es 1.0,
  el máximo de tokens 8192 y el contexto 128 000 (los modelos locales siguen con 0.3, 2048 y 32 768).
- **Búsqueda en la biblioteca lista desde el principio**: ya no depende de Ollama. Usa un modelo pequeño que funciona
  sin internet (≈118 MB), que se descarga solo la primera vez. Quien no hubiera cambiado el ajuste pasa a él
  automáticamente.
- **Varias consultas guardadas sobre la biblioteca**: cada una conserva sus mensajes y su conjunto de documentos
  (carpeta, etiqueta, fecha). Puedes tener varias abiertas a la vez, renombrarlas, borrarlas, **copiarlas** como
  Markdown o **guardarlas como archivo**, con las fuentes citadas. La consulta anterior se conserva como
  «Consultas anteriores».
- **Etiquetas en lote**: botón «Etiquetas» en la barra de selección. Cada etiqueta muestra si la tienen todas, algunas
  o ninguna de las sesiones elegidas; se pueden añadir y quitar varias a la vez, y crear nuevas, con un solo
  «Aplicar».
- Migración de base de datos v8 (probada sobre una copia de una biblioteca real: no se pierde nada).
- Revisado antes de publicar:
  - Un mismo modelo pedido dos veces a la vez (al arrancar, desde el asistente y al preguntar) se descarga una sola
    vez y queda íntegro. Comprobado con dos descargas simultáneas reales; sin el arreglo, la segunda fallaba.
  - Una pregunta a la biblioteca nunca espera a esa descarga: se responde con la búsqueda por palabras.
  - Quien ya tenía la biblioteca indexada con Ollama conserva ese motor (cambiarlo habría roto las búsquedas).
  - El asistente solo aplica lo que se descargó bien, no sustituye un asistente de IA ya configurado, y si algo
    falla vuelve a ofrecerse en el siguiente arranque.
  - Guardar un perfil de IA no espera a la prueba del modelo; la prueba da margen a los modelos que razonan.

## 0.6.7

Verificación final.

- **El texto de una sesión que termina de guardarse ya no se cuela en la siguiente grabación**: cada línea en
  directo lleva ahora su sesión y la pantalla descarta las que no son de la grabación actual.
- **Salir de la aplicación justo después de pulsar «Detener»** espera a que termine de cerrarse el archivo (por
  ejemplo, una conversión larga a FLAC) en vez de cortarla.
- Los archivos temporales de una conversión interrumpida por un cierre brusco se limpian al arrancar (la grabación
  original se conserva).

## 0.6.6

Quinta revisión: datos, descargas y uso con teclado.

- **Cerrar la ventana no corta una grabación**: con una grabación en curso, la X envía la ventana a la bandeja y la
  grabación continúa, aunque la opción de bandeja esté desactivada.
- **Biblioteca con más de 500 sesiones**: se muestra «Mostrar más antiguas» (antes, las más viejas no aparecían y
  parecían perdidas). Probado con 1500 sesiones.
- **La selección solo contiene sesiones visibles**: tras mover, archivar o filtrar, las sesiones que desaparecen de
  la lista dejan de estar marcadas, y no pueden llegar a la papelera en la siguiente acción por lotes.
- **Atajos globales**: si otro programa usa uno, los demás se activan igualmente y se avisa de cuál falló; los
  ajustes se guardan en cualquier caso.
- **Modelos**: no se puede borrar el que usa la grabación en curso; se libera la IA local antes de borrar su motor o
  su modelo; cancelar una descarga pausada de Hugging Face borra su archivo parcial.
- **Espacio en disco**: antes de descargar un modelo grande se comprueba que quede espacio (con 2 GB de reserva para
  las grabaciones) y se explica si no lo hay.
- **Diálogos accesibles**: el mantenimiento de audio se anuncia como diálogo, se cierra con Escape, mantiene el
  foco dentro y lo devuelve al cerrarse.

## 0.6.5

Cuarta revisión, centrada en no perder ni cortar nunca una grabación.

- **Una sola copia de la aplicación a la vez.** Si abres Transcriptor mientras ya está en marcha (por ejemplo,
  desde el menú Inicio con la primera en la bandeja), se trae al frente la ventana existente en vez de arrancar una
  segunda que cerraba la grabación de la primera como «interrumpida». Comprobado lanzándola dos veces.
- **Parar una grabación ya no bloquea la siguiente.** La sesión se cierra y su audio se enlaza al momento, y lo que
  quedaba por transcribir se guarda en segundo plano; puedes empezar otra grabación sin esperar. Al salir de la
  aplicación se espera a que termine de guardarse.
- Varias sesiones pueden estar terminando de guardarse a la vez y todas quedan protegidas (no se pueden borrar,
  convertir ni volver a transcribir hasta entonces).
- **FLAC**: la conversión final escribe a un archivo temporal y solo lo sustituye por el WAV si se lee entero; si
  falla (disco lleno), se conserva el WAV completo, sin dejar un FLAC cortado.
- Si el disco o la carpeta de audio desaparecen justo al parar, la sesión se enlaza a su archivo previsto en vez de
  quedarse sin audio.
- Tras elegir otra carpeta de datos hay que reiniciar antes de grabar (si no, la grabación iría a la carpeta antigua).
  Reiniciar ya no congela la ventana.
- La papelera y la retención de audio solo borran archivos de la carpeta de audio, y los envían a la Papelera de
  Windows.
- Dos arranques de grabación simultáneos ya no se pisan.

## 0.6.4

Tercera revisión (regresiones de los cambios anteriores).

- **Un hueco largo en la grabación** (equipo suspendido varias horas) se escribe como silencio sin reservar memoria:
  probado con 3 h, que antes pedían 660 MB.
- **Una sesión no se puede borrar, convertir ni volver a transcribir mientras termina de guardarse su
  transcripción**, no solo mientras graba.
- Los botones «Limpiar» y «Convertir ahora» no actúan si no se pudieron leer los ajustes (usarían valores por
  defecto en vez de los tuyos).
- La reindexación que termina con sesiones fallidas lo dice, en lugar de mostrarse como «completada».
- Al reinstalar un motor de IA local se detiene antes el servidor y el cambio de carpeta es atómico (si falla, se
  restaura el motor anterior).
- Si tras un cambio de modelo fallido no queda ningún modelo cargado, el estado lo indica.
- Iniciar una grabación sigue adelante aunque no se pueda detener la captura de niveles previa.

## 0.6.3

Segunda revisión completa (asistente de IA, exportación, búsqueda, ajustes y descargas).

- **Asistente de IA local**: el texto que se envía se ajusta al contexto real del motor local (antes podía pasarse y
  cortarse). Una primera línea muy larga ya no hace que se envíe más texto del previsto.
- **Cancelar una traducción** la detiene de verdad y no guarda un documento a medio traducir.
- **Google Gemini**: si bloquea una petición o corta la respuesta, se muestra el motivo en vez de una respuesta vacía.
- **Reindexar la biblioteca** cubre todas las sesiones (antes, solo las 1000 primeras) y, si una falla, sigue con
  las demás e informa de cuáles.
- **Subtítulos SRT/VTT**: sin entradas vacías, numeración correcta y sin cortes por líneas en blanco.
- **Descargas**: una conexión que se queda colgada falla al minuto (y se puede reanudar) en vez de bloquearse; no se
  reemplaza un motor mientras está en uso.
- **Ajustes**: si no se pueden leer, ya no se pueden guardar valores por defecto encima de los tuyos. «Limpiar»
  pide confirmación y usa la política guardada. El campo de atajos ya no atrapa el tabulador.
- **Reproductor**: la barra espaciadora ya no se apropia de los botones con foco.
- **Asistente**: al cambiar rápido de sesión no se mezclan sus documentos; «Detener» siempre libera la pantalla; no
  se pierde una pregunta escrita mientras se genera otra cosa.
- Al cambiar de modelo con la transcripción parada, si no queda ningún modelo cargado se avisa en vez de no
  transcribir nada.
- Pequeñas correcciones de texto (plurales, nombres de proveedor, ruta de ejemplo).

## 0.6.2

Robustez de la grabación (probada con cierres forzados reales) y correcciones.

- **Cierre forzado en plena grabación**: probado matando la grabación sin cerrarla. Al volver a abrir la app la
  sesión se cierra sola y conserva su audio: se recuperan unos 24 de 25 s en Opus, MP3 y WAV (antes, unos 15 s en
  Opus). El audio se vuelca a disco cada 2 s y Opus cierra una página Ogg por segundo.
- **Al detener una grabación**, la sesión se cierra y se enlaza su audio antes de esperar a que termine la cola de
  transcripción: si un modelo lento tarda minutos y la app se cierra, el audio ya no queda huérfano.
- **Aviso si el audio no se puede guardar** (disco lleno, carpeta no disponible) en vez de seguir «grabando» sin
  guardar nada.
- **Los servidores de IA y de Whisper se cierran con la app** aunque se cierre de golpe (antes podían quedarse
  ocupando memoria y gráfica). Probado matando el proceso.
- Marcas de tiempo calculadas con la hora de captura del audio: un procesador ocupado ya no desplaza el audio.
- Un fragmento que el motor no puede transcribir queda como tramo pendiente, en vez de perderse.
- Un hueco largo en el audio (equipo suspendido) se rellena por bloques, sin riesgo de quedarse sin memoria.
- Convertir un audio nunca sobrescribe otro archivo con el mismo nombre.
- No se puede borrar la sesión que se está grabando; los borrados solo afectan a la carpeta de audio y van a la
  Papelera de Windows.
- «Mostrar en la carpeta» selecciona bien el archivo aunque la ruta tenga espacios.
- La respuesta del motor de Whisper por gráfica nunca puede bloquear la transcripción por datos corruptos.

## 0.6.1

- **Whisper con Vulkan**: aceleración por gráfica para tarjetas **AMD, Intel y NVIDIA** (además de CUDA en NVIDIA).
  Descárgala en Modelos → Transcripción → «Aceleración por gráfica (Vulkan) para Whisper» (≈14 MB). Solo necesita el
  driver de la gráfica; no hay que instalar el SDK de Vulkan. Sin gráfica compatible, Whisper usa el procesador.
- **Modelos explica qué descargar**: cada motor de aceleración indica si es el recomendado para tu equipo (CUDA en
  NVIDIA; Vulkan en AMD o Intel) o si no aplica.
- **Revisión general de la aplicación** (código revisado por dos análisis independientes). Correcciones:
  - Un cierre inesperado durante una grabación ya no deja el audio sin enlazar: al arrancar se recupera por el
    identificador de la sesión.
  - Un Opus cortado a mitad (apagón, cierre forzado) se abre con lo grabado hasta ese punto, en vez de fallar.
  - Si falla la conversión a FLAC al terminar, se conserva el WAV con la grabación.
  - «Borrar solo el audio» envía los archivos a la Papelera de Windows, como el resto de borrados de audio.
  - «Convertir ahora» pide confirmación y usa los ajustes guardados, no los cambios sin guardar.
  - El monitor de niveles no puede parar la captura de una grabación en curso.
  - Mantenimiento de audio: si no se puede leer la carpeta, se muestra un error y un botón para reintentar.
  - Al reanudar con un modelo que no carga, el estado mostrado vuelve a leerse del motor.
  - Al convertir una sesión, se mantienen el formato y la calidad elegidos.
  - Los reintentos de transcripción muestran solo la sesión que se está procesando.

## 0.6.0

- **Asistente de IA local con tres motores**: CUDA (NVIDIA), Vulkan (NVIDIA, AMD, Intel) y solo procesador. La
  aplicación elige el mejor instalado para el equipo; Modelos marca como «Recomendado» el que conviene descargar.
  El motor CUDA incluye sus librerías (sin instalar CUDA). Medido con Qwen 3.5 9B en una RTX 3090: 129 tokens/s
  con CUDA, 109 con Vulkan y 8 en CPU.
- **Ajuste «Aceleración por gráfica»** aplicado también al asistente: «Solo procesador» ya no usa la gráfica.
- **Asistente**: flash attention activado y hilos ajustados (pocos con la gráfica, uno por núcleo físico en CPU).
- **Whisper en CPU**: un hilo por núcleo físico en lugar de un máximo de 8. Medido en un Ryzen de 12 núcleos:
  un 20 % más rápido (Whisper Small: 1,9 s frente a 2,4 s por cada 10 s de audio).
- Licencia MIT y avisos de terceros (THIRD-PARTY-NOTICES.md).

## 0.5.1

- **Cambiar modelo e idioma sin cortar la grabación**: con la transcripción parada, el modelo y el idioma de Grabar
  se pueden cambiar; se aplican al pulsar «Reanudar transcripción». El modelo anterior se descarga de memoria antes
  de cargar el nuevo. Si el nuevo no carga, se recupera el anterior y la transcripción sigue parada. La grabación
  de audio no se detiene en ningún momento: el cambio ocurre solo en el hilo de transcripción.
- **Pestaña «Audio» en cada sesión**: nombre del archivo, formato, tamaño, duración, calidad (kbps), muestreo,
  canales, fecha y ubicación. Permite **convertir el audio de la sesión** (Opus, MP3, FLAC, WAV) con aviso cuando no
  tiene sentido (por ejemplo, de Opus a WAV no gana calidad) y una recomendación, o **guardar una copia** en otro
  formato sin tocar la sesión. El archivo sustituido va a la Papelera de Windows.
- **Importar varios archivos a la vez**: «Importar y transcribir…» (uno tras otro, con progreso) e «Importar solo el
  audio…» (sesiones sin transcribir, para transcribirlas después).
- **Mantenimiento de audio** (Biblioteca y Ajustes → Mantenimiento): audios sin optimizar (WAV/FLAC grandes) para
  convertirlos en lote; archivos huérfanos sin sesión para crear sesiones con ellos o mandarlos a la Papelera de
  Windows; filtro de grabaciones por tamaño y antigüedad para optimizarlas o quitarles el audio en lote
  (se conservan transcripción, notas y documentos). La grabación en curso nunca aparece ni se toca.

## 0.5.0

- **Formato de audio elegible** (Ajustes → General): **Opus 24 kbps por defecto** (≈16 MB cada 90 min, voz muy nítida),
  MP3 (32–96 kbps), FLAC sin pérdidas (≈la mitad del WAV) o WAV. Las grabaciones nuevas se guardan ya en el formato
  elegido; el WAV de 16 kHz ya no se usa salvo que lo pidas. Botón «Convertir ahora» para pasar las grabaciones
  anteriores (el original se borra solo tras comprobar el nuevo archivo).
  AAC/M4A no se escribe (no hay codificador integrado), pero sí se puede importar.
- **Importar audio de cualquier programa**: MP3, M4A/AAC, Opus (OGG y WebM), Vorbis, FLAC, WAV, AIFF, CAF y
  el audio de vídeos MP4/MOV/MKV/WebM. Se transcribe igual que una sesión guardada.
- **Parar la transcripción sin parar la grabación**: botón «Parar transcripción» en Grabar. El audio sigue
  guardándose; el tramo no transcrito queda registrado y la sesión aparece como **Incompleta**, con el hueco
  visible en la transcripción. «Transcribir tramos pendientes» (Biblioteca) completa los huecos desde el audio.
- **Aceleración NVIDIA para Whisper**: nuevo descargable «Aceleración NVIDIA (CUDA) para Whisper» en Modelos
  (build oficial de whisper.cpp con las librerías CUDA incluidas, sin instalar nada más). Ajustes → Aceleración:
  «Automática» o «Solo procesador». Si el motor CUDA no arranca, se usa la CPU automáticamente.
- **Whisper más rápido en todos los equipos**: el estado de inferencia se reutiliza en vez de crearse por cada
  fragmento, flash attention activado, sin contexto entre fragmentos y, en las vistas previas en directo, una
  ventana de codificación recortada y una sola pasada.
- Migración de base de datos v7 (ajustes de audio y tabla de tramos no transcritos).

## 0.4.0

- **Eliminada la traducción en tiempo real** (opción en Grabar, subtítulos flotantes y comando `translate_text`).
  Se mantiene la traducción de sesiones guardadas.
- **Traducción de sesiones con el formato original**: una línea por fragmento, con su `[HH:MM:SS]` y su hablante.
  Se traduce por lotes numerados; si el modelo omite una línea, se conserva el original para no descuadrar.
- **Marcas de tiempo**: los documentos y respuestas siempre se generan con ellas. La casilla «Ver marcas de tiempo»
  solo las oculta en pantalla (y es el valor por defecto al exportar), sin regenerar nada.
- **Resumen rápido** (antes «Resumen informal»): breve y sencillo, qué trató la reunión y sus temas principales.
  Es la primera plantilla.
- **Búsqueda en documentos**: el buscador de la Biblioteca encuentra también actas, resúmenes y traducciones
  (índice FTS5 nuevo, migración v6) y abre el documento en el Asistente IA. Nuevo «Buscar en la transcripción» y
  «Buscar en el documento» con resaltado y saltos entre coincidencias.
- **Modelos de IA locales actualizados**: Qwen 3.5 0.8B / 2B / 4B / 9B, Gemma 4 E4B / 12B / 26B-A4B, Qwen 3.8 27B y
  Qwen 4 35B-A3B, todos con SHA-256 verificado. El motor arranca sin «razonamiento» largo para responder antes.
- **Buscador de Hugging Face**: busca cualquier modelo GGUF, elige el archivo (cuantización) y se descarga y verifica
  como los del catálogo.
- **Biblioteca**: casilla para seleccionar o deseleccionar todas (también en Archivo y Papelera) y botón «Vaciar
  papelera» siempre visible en la Papelera.
- **Biblioteca ↔ Asistente IA**: ambos muestran siempre la misma sesión al pasar de uno a otro; botón «Ver
  transcripción» en el asistente.
- **«Descargar o gestionar modelos…»** en los selectores de modelo de transcripción (Grabar y Volver a transcribir) y
  de IA, que llevan a la pestaña correspondiente de Modelos.
- **Transcripción en vivo** igual que la guardada: un fragmento por línea con su propia marca de tiempo.
- **Origen de audio** abreviado: Reunión, Aplicación, Sistema, Micrófono o Archivo.


## 0.3.0

### Transcripciones más limpias
- **Sin «Interlocutores» en cada frase.** Si no hay diarización, el texto de los demás no lleva etiqueta: se
  distingue por color y una línea lateral. Solo se etiqueta «Yo» cuando se graban ambos lados. La migración v5
  limpia las sesiones antiguas (`Interlocutores`, `Archivo`, y `Yo` en dictados).
- **Exportar con opciones**: cabecera, marcas de tiempo, nombres de hablantes (solo si los hay) y notas, cada una
  activable. Sin marcas de tiempo, las frases seguidas del mismo hablante se unen en párrafos. Las opciones se
  recuerdan.

### Biblioteca
- **Volver a transcribir** una sesión guardada con otro modelo, idioma, vocabulario o diarización. Las notas,
  etiquetas, carpeta y documentos de IA se conservan.
- **Solo grabar**: modo de grabación sin transcripción (no carga el modelo). La sesión queda «Sin transcribir» y se
  transcribe después desde la Biblioteca.
- **Mostrar el audio en la carpeta** (Explorador con el archivo seleccionado).
- **Renombrar** la sesión con el lápiz junto al título o con doble clic.
- **Arrastrar y soltar** sesiones (una o varias) sobre carpetas, «Sin carpeta», una etiqueta, Archivo o Papelera.
- **Selección múltiple** (casilla, Ctrl+clic, Mayús+clic) y acciones por lotes: mover, archivar, quitar el audio,
  papelera, restaurar y borrar para siempre.
- **Archivo y papelera**: borrar ahora manda a la papelera; se vacía sola tras los días configurados.
- **Borrar solo el audio** de una o varias sesiones.
- **Sesiones atascadas «en curso»**: se cierran solas al arrancar y hay un botón «Marcar como terminada». El WAV se
  actualiza cada 10 s, así un cierre inesperado conserva casi toda la grabación.
- **Etiquetas**: selector propio con sugerencias y «Crear…» (el `datalist` nativo no funcionaba bien en WebView2);
  los recuentos ya no incluyen sesiones archivadas o borradas.
- **Desplegables en modo oscuro**: ya no salen blancos (`color-scheme` y fondo explícito).
- Botón **Asistente IA** en cada sesión que abre el asistente con esa sesión concreta.

### Asistente IA
- **Resumen informal**: nueva plantilla que cuenta de qué iba la conversación, en tono cercano.
- **Mis notas** y **Marcas de tiempo**: casillas para incluir las notas en la consulta y para quitar las marcas de
  tiempo de las respuestas.
- **Exportar documentos generados** a Markdown, texto o JSON, sin marcas de tiempo por defecto.
- **Selector de sesión** con búsqueda por nombre y filtros de carpeta y etiqueta.
- **Traducir una sesión** entera a otro idioma; se guarda como un documento más.
- La configuración de modelos y conexiones se ha movido a **Modelos → Asistente IA**; el selector de modelo incluye
  «Añadir o configurar modelos…».
- Con transcripciones largas se conservan el principio y el final, en lugar de solo el principio.

### IA en este equipo
- Descarga del **motor llama.cpp** (build b13171, Vulkan con salida a CPU) y de modelos GGUF: Qwen 2.5 1.5B / 3B /
  7B y Gemma 3 4B, con SHA-256 verificado. «Usar» crea el perfil «IA local»; el servidor se arranca solo en
  127.0.0.1 al usarlo y se cierra al salir. Botón «Liberar memoria».

### Traducción en tiempo real
- Opción «Traducir en pantalla» en Grabar: muestra la traducción bajo cada frase (también en los subtítulos
  flotantes). Se guarda el audio y el texto originales; la traducción no se almacena.

### Ajustes
- **Iniciar con Windows** y **arrancar minimizado en la bandeja** (ambos desactivados por defecto).
- **Atajo para los subtítulos flotantes** (Ctrl+Shift+O por defecto).
- **Cambiar la carpeta de datos y la de modelos**, copiando el contenido o no; se aplica al reiniciar.
- **Mantenimiento**: resumen de la biblioteca, revisión automática y días de retención de la papelera.
- Interruptores de Ajustes alineados en una columna fija (antes se desplazaban).
- Columnas de la lista de modelos con ancho fijo (antes «En tu equipo» se descuadraba en algunas filas).


## 0.2.0

### Errores corregidos

- **Biblioteca no listaba sesiones** (`invalid args 'filter' for command 'list_sessions': missing field 'unfiledOnly'`).
  `SessionFilter` y `SearchFilters` exigían campos booleanos que el frontend no envía. Ahora todos los campos son
  opcionales en la deserialización (`#[serde(default)]`). Añadido test de regresión.
- **Sesiones que "desaparecían" al cambiar de filtro o de sesión.** Consecuencia del error anterior y de que el store
  borraba la selección. Rehecho `useLibraryStore`: una sola colección activa (todas / favoritas / sin carpeta /
  carpeta) + filtro de etiqueta, la sesión seleccionada se mantiene aunque quede fuera del filtro, y las respuestas
  fuera de orden se descartan.
- **Overlay en blanco que no se cerraba ni al salir.** En Windows, crear una ventana WebView2 desde un comando
  síncrono o desde el menú de la bandeja bloquea el bucle de eventos. El comando `toggle_overlay_window` es ahora
  `async`, el menú de la bandeja lo crea en otro hilo y hay un comando `hide_overlay_window` para el botón de cerrar.
- **Proceso huérfano al cerrar.** Con "minimizar a la bandeja" desactivado, cerrar la ventana principal dejaba vivo el
  proceso porque el overlay intercepta su propio cierre. Ahora se detiene la grabación en curso y se sale con
  `app.exit(0)`. "Salir" en la bandeja también finaliza la sesión activa antes de salir.
- **Eventos duplicados.** Cada vista registraba sus propios listeners (`transcript:*`, `ai:stream-*`, …) y, con
  React StrictMode, la limpieza asíncrona los dejaba sin desregistrar. Ahora hay un único puente de eventos global
  (`src/lib/eventBridge.ts`) con limpieza segura; la transcripción sigue llegando aunque cambies de vista.
- **Prueba de conexión IA fallida mostrada en verde.** Ahora se pinta en rojo cuando `ok = false`.
- **Formulario de conexiones IA vacío al entrar.** Carga el perfil por defecto.
- **El overlay sobrescribía las preferencias guardadas** de la ventana principal (comparten `localStorage`). La
  persistencia está desactivada en la ventana flotante.

### Backend (auditoría)

- **Respuestas de IA truncadas a los 120 s.** El timeout HTTP cubría toda la respuesta en streaming; ahora es de
  inactividad por lectura (`read_timeout`).
- **Errores dentro del stream** (OpenAI-compatible, OpenRouter, Anthropic) se mostraban como respuesta vacía. Ahora
  devuelven error visible.
- **Indexar una sola sesión podía borrar el índice de toda la biblioteca** al cambiar de modelo de embeddings.
  Ya no reinicia la tabla vectorial desde ese comando.
- **Re-indexar toda la biblioteca fallaba si la primera sesión estaba vacía** (dimensión no detectada). La dimensión
  se sondea antes del bucle.
- **Búsqueda léxica de RAG casi nunca devolvía nada**: exigía todas las palabras de la pregunta. Ahora usa OR sobre
  términos significativos (sin palabras funcionales).
- **Cerrar o salir bloqueaba el hilo de la interfaz** mientras se vaciaba la cola de transcripción. Ahora se hace en
  un hilo de trabajo antes de salir.
- **Carrera al abrir el overlay con dos clics seguidos** ("label already exists"). Protegido.
- **Probar el audio o el WAV durante una transcripción la paraba en silencio.** Ahora se rechaza con un mensaje.
- **Silenciar el micrófono desalineaba las marcas de tiempo** frente al canal de los demás. Ahora se graba silencio.
- **Pausar no excluía el tiempo pausado** del cronómetro (y por tanto de las notas). Ahora sí.
- **Importar un modelo local calculaba el SHA-256 en el hilo de la interfaz** (congelaba la app con modelos grandes).
- **Preferencias guardadas con campos que faltan** podían impedir iniciar la transcripción. Deserialización con
  valores por defecto y fusión profunda al cargar.

### Audio en vivo

- **Ya no se pierde audio cuando el modelo va lento.** La detección de voz nunca se bloquea esperando a la
  transcripción (cola sin límite); antes, al llenarse, la captura descartaba fragmentos en silencio. Si aun así se
  descarta algo (equipo bloqueado), queda registrado en el log.
- **Aviso en pantalla** cuando hay más de 8 s de conversación pendiente de transcribir.
- **Los resultados provisionales ya no frenan a los definitivos:** se descartan los que ya están superados y solo se
  re-transcriben los últimos 8 s de una frase larga.
- **Marcas de tiempo según el reloj de captura.** Si un canal deja de enviar audio (en el modo «Aplicación», cuando
  la aplicación está en silencio), el hueco se rellena con silencio en la línea de tiempo y en el WAV. Así tú y los
  demás quedáis alineados entre vosotros y con el audio.
- **Pausar cierra la frase en curso**: lo dicho antes y después de la pausa ya no se junta en un mismo fragmento.
- **WAV de la sesión** mezclado por posición en la línea de tiempo (antes se emparejaban muestras por orden de
  llegada, lo que desplazaba un canal respecto al otro).

### Pendiente (detectado, no corregido en esta versión)

- Descargas de modelos sin timeout de lectura ni verificación SHA-256 en el catálogo.
- Resto de comandos síncronos que hacen E/S pesada (listado de modelos, estadísticas de audio).
- Recuperación vectorial por sesión (`search_chunks_vector_filtered`) puede no encontrar fragmentos de esa sesión en bibliotecas grandes.
- Ollama: no se envía `num_ctx`, así que el contexto real puede ser menor que el configurado.

### Interfaz

- Rediseño completo, más compacto y orientado a la tarea. Navegación lateral de 4 secciones (Grabar, Biblioteca,
  Asistente IA, Modelos) + Ajustes; desaparecen las etiquetas de "Fase N" y los textos de hoja de ruta.
- Cada vista ocupa el alto de la ventana y solo hace scroll el panel que lo necesita: ya no se desplazan cuadros de
  texto ni la página entera.
- **Transcripción en vivo**: panel a toda altura, agrupado por turnos de hablante, que sigue el directo de forma
  automática y deja de hacerlo si subes a leer (botón "Volver al directo"). Texto provisional con cursor.
- Indicador "Transcribiendo" con cronómetro siempre visible en la barra lateral (RGPD) y punto rojo en "Grabar".
- **Biblioteca** en tres columnas: colecciones (plegable), lista agrupada por día con búsqueda con espera
  (debounce) y resaltado, y detalle con reproductor fijo abajo, seguimiento del segmento que suena, edición con
  doble clic, dividir en la posición del cursor, unir fragmentos, renombrar hablantes y notas en pestaña aparte.
- **Asistente IA** con pestañas (Una sesión, Toda la biblioteca, Plantillas, Conexiones), documentos y chat lado a
  lado con scroll independiente.
- **Modelos** agrupados por función (transcripción, detección de voz, interlocutores, búsqueda) con recomendación
  según el hardware.
- **Ajustes** con pestañas; el antiguo "Diagnóstico base" pasa a Ajustes → Sistema.
- Paleta propia (gris frío tipo Windows 11 + acento verde azulado para "Tú" y violeta para "Los demás"), tipografía
  Segoe UI Variable y Cascadia para tiempos.

### Nuevas funciones

- Diálogos nativos de Windows (`tauri-plugin-dialog`): "Transcribir un archivo…" y "Exportar → Guardar como…" ya no
  obligan a pegar rutas a mano.
- Captura de atajos globales pulsando la combinación.
- Notas y marcadores rápidos en vivo desde el panel de transcripción (Intro).
- Barra espaciadora para reproducir/pausar en la Biblioteca.
- Se recuerdan entre sesiones: tema, modo de captura, modelo, idioma, carpeta, vocabulario y parámetros VAD.
- Vista previa de la interfaz en navegador con backend simulado (`npm run dev` fuera de Tauri) para iterar el diseño.
