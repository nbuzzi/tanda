---
title: Funciones incluidas
description: Las 352 funciones y métodos incluidos, con sus tipos y lo que tocan.
editUrl: false
---

<!-- Made by tools/builtins.mjs. Change crates/core/src/builtins.rs or src/data/builtins.*.json instead. -->

Esta página tiene todas las funciones que vienen con Tanda, para buscar un nombre, sus tipos y lo que toca. Son 352. `tanda builtins PALABRA` busca lo mismo en la terminal.

`[T].map(fn(T) -> U) -> [U]` es un método: se llama `xs.map(f)`. `T`, `U`, `K`, `V` y `E` son cualquier tipo. Una función sin punto adelante también se puede llamar como método de su primer argumento: `read(p)` y `p.read()` son lo mismo. Un rango sirve donde sirve una lista de Int.

Una función incluida que falla detiene el programa, y no cambia ningún archivo. [Errores](/es/errors/) explica cómo seguir en ese caso.

## Archivos

| Forma | Toca | Qué hace |
|---|---|---|
| <code id="fn-read"><b>read</b>(Str) <i>-&#62;</i> Str</code> | `read` | El texto de un archivo, con `\n` como fin de línea sin importar cuál tenga el archivo. Error R010 si el archivo no está, y R004 si no es UTF-8 o UTF-16 válido: para esos, usá `read_bytes`. Un archivo de más de 100 MB también es R010. |
| <code id="fn-read_bytes"><b>read_bytes</b>(Str) <i>-&#62;</i> Bytes</code> | `read` | Los bytes de cualquier archivo, sin cambios. Error R010 si el archivo no está. Para comparar archivos alcanza con `read_bytes(path).sha256()`. |
| <code id="fn-exists"><b>exists</b>(Str) <i>-&#62;</i> Bool</code> | `read` | Dice si en esa ruta hay un archivo o una carpeta. Un enlace cuenta según adónde lleva. Ve lo que el propio programa ya escribió o borró. |
| <code id="fn-stat"><b>stat</b>(Str) <i>-&#62;</i> File</code> | `read` | Lo que se sabe de un archivo o carpeta: ruta, nombre, extensión sin el punto, tamaño en bytes, segundos desde 1970 de su último cambio y si es una carpeta. El tamaño de una carpeta es 0. Error R010 si no está. |
| <code id="fn-files"><b>files</b>(Str) <i>-&#62;</i> [File]</code> | `read` | Los archivos que coinciden con un glob, ordenados por ruta. `*` y `?` no salen del nombre de una carpeta, `**` atraviesa carpetas, y también sirven `[ab]` y `{a,b}`. Una ruta sin estos signos es ese archivo, o todos los que están debajo de esa carpeta. Deja afuera lo que git ignora y `.git`. Si nada coincide, la lista está vacía; solo es error R010 si no está la carpeta que va antes del primer signo. |
| <code id="fn-search"><b>search</b>(Str, Str) <i>-&#62;</i> [Hit]</code> | `read` | Cada línea que coincide con una regex en los archivos de un glob, con su ruta y su número, que empieza en 1. El glob va primero: `search("src/**/*.ts", r"TODO\|FIXME")`. Los archivos que no son texto se saltean, y si no hay ninguna línea la lista está vacía. Más de 10 000 líneas es error R009; una regex mal escrita, R004. |
| <code id="fn-write"><b>write</b>(Str, Str)</code> | `write` | Crea un archivo o reemplaza todo su texto. Crea las carpetas que falten. Un archivo que ya está conserva su BOM, su codificación y sus fines de línea, y volver a escribir el mismo texto no cuenta como cambio. |
| <code id="fn-write_bytes"><b>write_bytes</b>(Str, Bytes)</code> | `write` | Crea un archivo o reemplaza todos sus bytes, exactamente como se los das. Crea las carpetas que falten. |
| <code id="fn-append"><b>append</b>(Str, Str)</code> | `write` | Agrega texto al final de un archivo, y lo crea si no está. No agrega un salto de línea por su cuenta: `append("log.txt", "done\n")`. |
| <code id="fn-edit"><b>edit</b>(Str, Str, Str)</code> | `write` | Reemplaza el único lugar donde está el texto viejo. Error R014 si no está, con las líneas más parecidas, o si está más de una vez, con los números de esas líneas. Los fines de línea no importan. `edit("app.toml", "port = 80", "port = 8080")`. |
| <code id="fn-edit_all"><b>edit_all</b>(Str, Str, Str) <i>-&#62;</i> Int</code> | `write` | Reemplaza todos los lugares donde está el texto viejo y dice cuántos eran. Error R014 si no hay ninguno. |
| <code id="fn-patch"><b>patch</b>(Str) <i>-&#62;</i> Int</code> | `write` | Aplica un diff unificado, como el que escribe `git diff`, a uno o varios archivos, y dice a cuántos. Puede crear, borrar y renombrar archivos. Una parte puede estar hasta 200 líneas más lejos de lo que dice el diff. Si una parte no entra, no se aplica nada: error R014 con la línea que difiere. |
| <code id="fn-remove"><b>remove</b>(Str)</code> | `write` | Borra un archivo, un enlace o una carpeta vacía. Error R010 si no está o si la carpeta tiene algo adentro: para eso está `remove_all`. |
| <code id="fn-remove_all"><b>remove_all</b>(Str) <i>-&#62;</i> Int</code> | `write` | Borra una carpeta con todo lo que tiene, también lo que git ignora, y dice cuántos archivos eran. Error R010 si no está. |
| <code id="fn-rename"><b>rename</b>(Str, Str)</code> | `write` | Mueve un archivo o una carpeta a otra ruta, y crea las carpetas que falten ahí. Error R010 si en la ruta nueva ya hay algo. |
| <code id="fn-copy"><b>copy</b>(Str, Str)</code> | `write` | Copia un archivo. Si en la ruta nueva ya hay uno, lo reemplaza, y crea las carpetas que falten. No copia carpetas enteras: recorré `files(...)`. |
| <code id="fn-save"><b>save</b>()</code> | `read` | Escribe todos los cambios de archivos hechos hasta ahí, juntos, para un programa que sigue mucho tiempo. Si falla, no se escribió nada. Un error posterior deshace solo lo que vino después, también dentro de `try`, y `tanda undo` deshace un `save()` por vez. En un plan y en un test no escribe nada. Dentro de `par_map` es error R011. |
| <code id="fn-clock"><b>clock</b>() <i>-&#62;</i> Float</code> | `read` | Segundos en un reloj que nunca retrocede, para medir: `let start = clock();`, y después `clock() - start`. Un solo valor no dice nada, porque no está fijado desde dónde cuenta el reloj. Para la fecha está `now()`. |
| <code id="fn-http_file"><b>http_file</b>(Str, Str) <i>-&#62;</i> HttpResponse</code> | `read` | Una respuesta con un archivo de una carpeta, para estilos, imágenes y scripts: `http_file("public", path)`. `path` puede venir de un visitante: lo que sale de la carpeta, los nombres con un punto adelante y los archivos que no están dan 404. El tipo sale de la terminación del nombre, y un navegador que ya lo tiene recibe 304. |
| <code id="fn-log_debug"><b>log_debug</b>(Str)</code> | `read` | Una línea para quien busca un error: `log_debug(f"asked {url}")`. No se escribe a menos que antes se llame `log_level("debug")`. |
| <code id="fn-log_info"><b>log_info</b>(Str)</code> | `read` | Una línea con la hora e `INFO` en la salida de errores, para que no se mezcle con lo que imprime el programa: `log_info(f"order {id} paid")`. Los saltos de línea y otros caracteres de control del texto se escapan, así que lo que manda un visitante no puede empezar una línea propia. Donde la salida se junta para quien llamó, como en el servidor MCP, la línea es parte de ella. |
| <code id="fn-log_warn"><b>log_warn</b>(Str)</code> | `read` | Lo mismo con `WARN`: algo está mal y el programa sigue. |
| <code id="fn-log_error"><b>log_error</b>(Str)</code> | `read` | Lo mismo con `ERROR`: algo falló. No termina el programa. |
| <code id="fn-log_level"><b>log_level</b>(Str)</code> | `read` | Deja afuera las líneas de un nivel menor: `debug`, `info` (el de siempre), `warn`, `error`, u `off` para no escribir ninguna. `log_level(env("LOG")?.or("info"))` deja que elija quien corre el programa. Error R001 con otro texto. |

## Bases de datos: Db y Cursor

| Forma | Toca | Qué hace |
|---|---|---|
| <code id="fn-sqlite"><b>sqlite</b>(Str) <i>-&#62;</i> Db</code> | `write` | Abre una base de datos de SQLite en un archivo, y la crea si no está. El programa necesita `write` para el archivo. `sqlite(":memory:")` no tiene archivo y no necesita nada. Abrir otra vez el mismo archivo da el mismo `Db`. Con `--plan` y en los tests trabaja sobre una copia en memoria. Error R010 si la carpeta no está. Mirá [Bases de datos](/es/databases/). |
| <code id="fn-postgres"><b>postgres</b>(Str) <i>-&#62;</i> Db</code> | `net` | Se conecta a un PostgreSQL: `postgres(env("DATABASE_URL").expect("no DATABASE_URL"))` con `postgres://user:password@host:5432/database`. Con otra computadora va cifrada y se revisa el certificado; `?sslmode=require` o `disable` piden menos, y `sslrootcert=FILE` confía en otros. La misma dirección vuelve a dar el mismo `Db`, con hasta 16 conexiones detrás. |
| <code id="fn-db-query">Db.<b>query</b>(Str, P) <i>-&#62;</i> [T]</code> | `read` | Todas las filas de una consulta, con el tipo que pedís: `db.query::<User>("select * from users where age > @min", {min: 18})`. Un struct toma las columnas que se llaman como sus campos, una tupla las toma en orden, y cualquier otro tipo toma la única columna. Sin un tipo, las filas son Json. Los parámetros son un registro, un mapa, o un solo valor cuando el SQL tiene un solo `@nombre`. Error R015 si la base rechaza el SQL, R003 si a un campo le falta su columna, y R004 si un valor no encaja, como un null sin `Option`. |
| <code id="fn-db-one">Db.<b>one</b>(Str, P) <i>-&#62;</i> Option&#60;T&#62;</code> | `read` | La única fila, o None: `db.one::<User>("select * from users where id = @id", id)`. Más de una fila es el error R015. Los tipos y los parámetros son como en `query`. |
| <code id="fn-db-run">Db.<b>run</b>(Str, P) <i>-&#62;</i> Int</code> | `read` | Corre SQL que cambia algo, y dice cuántas filas se insertaron, cambiaron o borraron. Con una lista de registros corre la sentencia una vez para cada uno, todos o ninguno. Sin parámetros el texto puede tener varias sentencias, como las que crean las tablas. |
| <code id="fn-db-many">Db.<b>many</b>(Str, P) <i>-&#62;</i> T</code> | `read` | Varias sentencias de una vez, con una tupla para sus resultados: una lista toma todas las filas, y un `Option` la única. `db.many::<([User], Option<Int>)>("select * from users; select count(*) from users")`. Las sentencias que no dan filas corren y no tienen lugar en la tupla. |
| <code id="fn-db-call">Db.<b>call</b>(Str, P) <i>-&#62;</i> [T]</code> | `read` | Llama a un stored procedure o una función de PostgreSQL por su nombre, con sus argumentos por nombre, y da sus filas: `db.call::<Move>("bank.transfer", {source: 1, target: 2})`. SQLite no tiene, y lo dice con el error R015. |
| <code id="fn-db-insert">Db.<b>insert</b>(Str, P) <i>-&#62;</i> Int</code> | `read` | Escribe un struct, un registro o un mapa como fila nueva, o una lista de ellos, y dice cuántos: `db.insert("users", User { id: None, name: "Ana" })`. Los nombres de los campos son las columnas. Un campo que es None en todos queda afuera, así la base pone un `id` o lo que dice la tabla. Una lista se escribe entera o nada. |
| <code id="fn-db-update">Db.<b>update</b>(Str, P, Str) <i>-&#62;</i> Int</code> | `read` | Cambia la fila cuya clave tiene el valor de ese campo, y dice cuántas filas había: `db.update("users", {id: 7, name: "Ana"}, "id")`. Los otros campos son las columnas que cambian, y None escribe null. También toma una lista, todos o ninguno. |
| <code id="fn-db-migrate">Db.<b>migrate</b>(Str) <i>-&#62;</i> [Str]</code> | `read` | Corre los archivos con SQL de una carpeta que esta base todavía no tiene, en orden, y da sus nombres: `db.migrate("migrations")`. Cada uno es una transacción. Una carpeta fuera del proyecto necesita `read`, igual que con `read(...)`. Error R015 si uno falla o cambió después de correr, y R010 si la carpeta no está. Mirá [Migraciones](/es/migrations/). |
| <code id="fn-db-cursor">Db.<b>cursor</b>(Str, P) <i>-&#62;</i> Cursor</code> | `read` | Las filas de una consulta de a una, para cuando son más de las que conviene tener en memoria: `let rows = db.cursor("select * from log"); while let Some(r) = rows.next::<Entry>() { }`. Se queda con una conexión hasta la última fila, o hasta `close()`. |
| <code id="fn-db-transaction">Db.<b>transaction</b>(fn(Db) <i>-&#62;</i> T) <i>-&#62;</i> T</code> | `undefined` | Todo o nada. La función recibe la transacción, que también es un `Db`, y lo que hace con ella se escribe cuando termina. Un error, o un `Err` como valor, deshace todo. El valor de la función es el valor de la llamada. Una adentro de otra se puede deshacer sola. Usar el propio `db` adentro de su transacción es el error R015. |
| <code id="fn-db-limit">Db.<b>limit</b>(Float)</code> | `read` | Los segundos que puede tardar como mucho cada sentencia de esta base desde ahora. Después se corta, con el error R015. Sin esto, solo el fin de la ejecución corta una sentencia. |
| <code id="fn-cursor-next">Cursor.<b>next</b>() <i>-&#62;</i> Option&#60;T&#62;</code> | `read` | La fila siguiente, o None después de la última: `rows.next::<User>()`. Los tipos son los de `query`. |

## Programas, red y entorno

| Forma | Toca | Qué hace |
|---|---|---|
| <code id="fn-exec"><b>exec</b>(Str, [Str]) <i>-&#62;</i> Out</code> | `exec` | Ejecuta un programa y da su código de salida, su salida y sus errores. Error R012 si el código no es 0, con lo que dijo el programa, o si el programa no existe. No hay shell, así que cada argumento llega tal cual: `exec("git", ["log", "-1", "--format=%s"]).out.trim()`. |
| <code id="fn-try_exec"><b>try_exec</b>(Str, [Str]) <i>-&#62;</i> Out</code> | `exec` | Como `exec`, pero un código distinto de 0 no es un error: mirá `.code`. Si el programa no existe, sigue siendo error R012. |
| <code id="fn-exec_in"><b>exec_in</b>(Str, [Str], Str) <i>-&#62;</i> Out</code> | `exec` | Como `exec`, y le da al programa un texto como entrada: `exec_in("sort", ["-u"], "b\na\n").out`. |
| <code id="fn-get"><b>get</b>(Str) <i>-&#62;</i> Resp</code> | `net` | Pide una dirección con HTTP GET. Error R013 si no hay conexión en 30 segundos, si el estado es 400 o más, después de 10 redirecciones, y si la respuesta no es texto. Los nombres de `headers` van en minúsculas: `get(url).headers["content-type"]`. |
| <code id="fn-post"><b>post</b>(Str, Str, &#123;Str: Str&#125;) <i>-&#62;</i> Resp</code> | `net` | Envía un texto con HTTP POST y estos encabezados. Sin `content-type` va como texto común, así que JSON lo necesita: `post(url, data.to_json(), {"content-type": "application/json"})`. Los errores son los de `get`. En un plan se rechaza, y nada lo puede deshacer. |
| <code id="fn-request"><b>request</b>(Str, Str, Str, &#123;Str: Str&#125;) <i>-&#62;</i> Resp</code> | `net` | Envía un pedido con uno de los métodos GET, HEAD, POST, PUT, PATCH, DELETE y OPTIONS, escritos así; otro es error R013. `""` es sin cuerpo y `{:}` sin encabezados. Cualquier estado es una respuesta, también 404 y 500: `request("HEAD", url, "", {:}).status == 404`. Solo son error R013 que no haya conexión, que no haya respuesta en 30 segundos, más de 10 redirecciones, y una respuesta rota, que no es texto o de más de 100 MB. Un cuerpo sin `content-type` va como texto común. En un plan solo funcionan GET, HEAD y OPTIONS. |
| <code id="fn-connect"><b>connect</b>(Str) <i>-&#62;</i> Tcp</code> | `net` | Se conecta a un host y puerto: `connect("example.com:80")`, `connect("[::1]:80")`. Lo intenta 30 segundos como máximo. Error R013 si nadie responde. No hay cifrado. |
| <code id="fn-listen"><b>listen</b>(Str) <i>-&#62;</i> Listener</code> | `listen` | Espera conexiones en un puerto. `listen("8080")` es solo para programas de esta computadora, y `listen("0.0.0.0:8080")` para todos los que llegan a ella (`[::]:8080` para IPv6). Con `"0"` el sistema elige un puerto libre, y `l.port()` lo dice. |
| <code id="fn-udp"><b>udp</b>() <i>-&#62;</i> Udp</code> | `read` | Algo que envía paquetes con `send_to`. Solo recibe de aquellos a quienes les envió. Si el primer paquete va a esta computadora, solo llega a esta computadora. |
| <code id="fn-listen_udp"><b>listen_udp</b>(Str) <i>-&#62;</i> Udp</code> | `listen` | Recibe paquetes de cualquiera, en un lugar escrito como en `listen`. |
| <code id="fn-env"><b>env</b>(Str) <i>-&#62;</i> Option&#60;Str&#62;</code> | `env` | El valor de una variable del entorno, o None si no está definida. Una variable definida y vacía es `Some("")`. |
| <code id="fn-args"><b>args</b>() <i>-&#62;</i> [Str]</code> | `read` | Los textos que van después de `--` en la línea de comandos: con `tanda p.tanda -- a.csv 10`, `args()` da `["a.csv", "10"]`. Sin ellos es una lista vacía, y siempre lo es en la herramienta del servidor MCP. Un número se lee con `args()[1].int()`. |
| <code id="fn-stdin"><b>stdin</b>() <i>-&#62;</i> Str</code> | `read` | El texto de la entrada estándar, completo: `git log \| tanda p.tanda`. Si lo pedís otra vez, es el mismo texto. Error R010 si no llega nada por un pipe, si el programa mismo vino por la entrada estándar (`tanda -`), en los tests, en la herramienta del servidor MCP, y si tiene más de 100 MB. |
| <code id="fn-wait"><b>wait</b>(Float)</code> | `read` | No hace nada durante esa cantidad de segundos: `wait(0.5)`. Entre dos miradas a algo que cambia, le deja la computadora a los demás. Cuenta para el límite de tiempo, así que un programa que se queda necesita la opción `--seconds 0`. Un tiempo negativo es error R001. |

## En todas partes

| Forma | Qué hace |
|---|---|
| <code id="fn-print"><b>print</b>(T)</code> | Muestra un valor en una línea antes del resultado. Acepta cualquier tipo, pero un solo argumento: `print(f"{name}: {size}")`. None se muestra como `None`, y las listas y registros, como JSON. |
| <code id="fn-fail"><b>fail</b>(Str) <i>-&#62;</i> !</code> | Detiene el programa con error R008 y este mensaje, y no cambia ningún archivo. Va donde se espera un valor de cualquier tipo, por ejemplo en una rama de `match`. Dentro de `try`, el mensaje pasa a ser el `Err`. |
| <code id="fn-min"><b>min</b>(T, T) <i>-&#62;</i> T</code> | El menor de dos valores que tienen orden: números, textos, Bool, y tuplas y listas de estos. `min(3, 8)` da `3`. Para una lista está `xs.min()`. |
| <code id="fn-max"><b>max</b>(T, T) <i>-&#62;</i> T</code> | El mayor de dos valores que tienen orden. `max("a", "b")` da `"b"`. De `NaN` y un número da `NaN`, y `min` da el número. Para una lista está `xs.max()`. |
| <code id="fn-str"><b>str</b>(T) <i>-&#62;</i> Str</code> | Cualquier valor como texto: un Str tal cual, una lista o un registro como JSON en una línea. `str(2.0)` da `"2.0"` y `str([1, 2])` da `"[1,2]"`. Un f-string hace lo mismo: `f"{x}"`. |
| <code id="fn-now"><b>now</b>() <i>-&#62;</i> Int</code> | La hora en segundos enteros desde el comienzo de 1970 en UTC. `now() - f.modified` es la edad de un archivo. |
| <code id="fn-date"><b>date</b>(Int) <i>-&#62;</i> Str</code> | Los segundos desde 1970 como fecha en UTC. `date(0)` da `"1970-01-01T00:00:00Z"`, y `date(0)[..10]` da `"1970-01-01"`. Fuera de los años 0 a 9999 es error R001. |
| <code id="fn-path_join"><b>path_join</b>(Str, Str) <i>-&#62;</i> Str</code> | Une dos partes de una ruta con un solo `/`. `path_join("src/", "/a.ts")` da `"src/a.ts"`, y una parte vacía no agrega nada. No resuelve los `..`. |
| <code id="fn-to_json"><b>to_json</b>(T) <i>-&#62;</i> Str</code> | Cualquier valor como JSON en una línea, con los campos y claves en su orden. `[1, 2].to_json()` da `"[1,2]"`. None es null, y las claves que no son texto pasan a texto. `inf` y `NaN` son error R004. Las funciones y los Bytes los rechaza el verificador. |
| <code id="fn-to_json_pretty"><b>to_json_pretty</b>(T) <i>-&#62;</i> Str</code> | Lo mismo que `to_json`, en varias líneas con 2 espacios. No termina con un salto de línea: `write("a.json", data.to_json_pretty() + "\n")`. |
| <code id="fn-to_yaml"><b>to_yaml</b>(T) <i>-&#62;</i> Str</code> | Cualquier valor como YAML. Un texto que se podría leer como otra cosa, como `"yes"` o `"007"`, va entre comillas. No conserva los comentarios de un archivo leído. |
| <code id="fn-shared"><b>shared</b>(T) <i>-&#62;</i> Shared&#60;T&#62;</code> | Crea un lugar que todos los que lo tienen leen y cambian juntos. Cualquier otro valor del lenguaje se copia, así que esto es lo que un servidor guarda entre pedidos: `let hits = shared(0);`. Adentro puede haber cualquier dato, pero ninguna función y ningún otro `Shared` (C023). [Services y estado](/es/services/) lo muestra. |
| <code id="fn-web_serve"><b>web_serve</b>(Str)</code> | Escucha en una dirección como `"127.0.0.1:8080"` y llama a la función cuya annotation corresponde a cada pedido: `@get`, `@post`, `@page`, `@ws` y las demás. Muestra `listening http://...` cuando está listo, y termina cuando se detiene el programa. Necesita `listen`, y `--seconds 0` para seguir más de un minuto. Puede haber muchas conexiones abiertas a la vez, y corre un handler por vez. [Hacer una API web](/es/web-api/) lo muestra. |
| <code id="fn-web_ask"><b>web_ask</b>(Str, Str, T, &#123;Str: Str&#125;) <i>-&#62;</i> HttpResponse</code> | Manda un pedido a las rutas del mismo programa y da la respuesta, sin abrir un puerto: `web_ask("GET", "/hello/Ana", "", {:}).status`. El cuerpo es un Str, o Bytes para lo que no es texto, como un [formulario con archivos](/es/forms/#archivos). También corre todo lo que está alrededor del handler, así que un `test` puede probar una API entera. Los nombres de los encabezados van en minúsculas. Error R004 para un método que no existe o una dirección que no empieza con `/`. [Alrededor de tus handlers](/es/middleware/) lo muestra. |
| <code id="fn-web_use"><b>web_use</b>(T)</code> | En un `test`: este valor ocupa el lugar del service con su tipo, para cada `web_ask` que sigue. Así un test tiene una base de datos en memoria, o alguien con la sesión iniciada. Fuera de los tests es C023. [Reglas, OpenAPI y tests](/es/validation/) lo muestra. |
| <code id="fn-web_tick"><b>web_tick</b>(Int)</code> | En un `test`: corre los jobs de `@every` que un servidor correría en esa cantidad de segundos, en el orden de sus horas y sin esperar. `web_tick(60)` corre dos veces un job de `"30 s"`. El tiempo del test sigue de una llamada a la otra, y `clock()` y `now()` no lo siguen. Si alguna corrida falla, las demás igual ocurren y después `web_tick` es el error de la primera, así que `try { web_tick(60) }` lo puede mirar. Error R001 con un número negativo o más de 366 días, R009 con más de 10.000 corridas, y C023 fuera de los tests. |
| <code id="fn-openapi"><b>openapi</b>(Str, Str) <i>-&#62;</i> Json</code> | Describe las rutas del programa en OpenAPI 3.1, con sus tipos y las reglas de sus campos: `@get("/openapi.json") fn docs() -> Json { openapi("Shop", "1.0") }`. Los textos son el título y la versión de tu API. [Reglas, OpenAPI y tests](/es/validation/) lo muestra. |
| <code id="fn-mistakes"><b>mistakes</b>(T) <i>-&#62;</i> &#123;Str: Str&#125;</code> | Lo que no cumple las reglas de un struct, como `@min(1)` antes de un campo, por el nombre del campo: `{"units": "it is less than 1"}`. Un mapa vacío dice que está todo bien. El cuerpo de un pedido se revisa solo, así que esto es para valores de archivos, de bases de datos y para tests. [Reglas, OpenAPI y tests](/es/validation/) lo muestra. |
| <code id="fn-http_json"><b>http_json</b>(Int, T) <i>-&#62;</i> HttpResponse</code> | Una respuesta con un valor como JSON, y su `Content-Type`. `http_json(404, {error: "no such order"})`. El estado es un número de 100 a 599. |
| <code id="fn-http_text"><b>http_text</b>(Int, Str) <i>-&#62;</i> HttpResponse</code> | Una respuesta con texto simple en UTF-8. |
| <code id="fn-http_html"><b>http_html</b>(Int, Str) <i>-&#62;</i> HttpResponse</code> | Una respuesta con un texto que ya es HTML. Lo que viene de un visitante se tiene que escapar antes: eso hacen `text` y `render_html`. |
| <code id="fn-http_page"><b>http_page</b>(Str, HtmlNode) <i>-&#62;</i> HttpResponse</code> | Una página entera a partir de un título y un árbol de `el` y `text`, con un estilo chico y el script que hace funcionar `on:click` y `on:submit`. Solo corren los scripts que vos pusiste con `el("script", ...)`. [Páginas desde el servidor](/es/ssr/) lo recorre. |
| <code id="fn-http_response"><b>http_response</b>(Int, Str, &#123;Str: Str&#125;) <i>-&#62;</i> HttpResponse</code> | Una respuesta con todo a mano. Para mandar a alguien a otro lado: `http_response(303, "", {"Location": "/"})`. |
| <code id="fn-el"><b>el</b>(Str, &#123;Str: Str&#125;, [HtmlNode]) <i>-&#62;</i> HtmlNode</code> | Un elemento de una página: su etiqueta, sus atributos y lo que tiene adentro. Error R001 si la etiqueta no es un nombre simple. `"on:click": "/path"` como atributo manda un clic a la función con `@action("/path")`. |
| <code id="fn-text"><b>text</b>(Str) <i>-&#62;</i> HtmlNode</code> | Un texto de una página. `<`, `>`, `&` y las comillas se escapan, así que nunca pasa a ser una etiqueta. |
| <code id="fn-fragment"><b>fragment</b>([HtmlNode]) <i>-&#62;</i> HtmlNode</code> | Varios nodos como uno, sin un elemento alrededor. |
| <code id="fn-render_html"><b>render_html</b>(HtmlNode) <i>-&#62;</i> Str</code> | El HTML de un nodo. `render_html(el("b", {:}, [text("1 < 2")]))` da `<b>1 &lt; 2</b>`. |
| <code id="fn-form"><b>form</b>(T) <i>-&#62;</i> Form</code> | Un `Form` a partir de un struct: cada campo como texto en `values`, y ningún error en `errors`. Con eso una página muestra un [formulario](/es/forms/), y las reglas agregan lo que está mal: `form.errors["seats"] = "From 1 to 8"`. |
| <code id="fn-http_cors"><b>http_cors</b>(HttpResponse, Str) <i>-&#62;</i> HttpResponse</code> | La misma respuesta, con los encabezados que dejan que las páginas de otro sitio la lean: `http_json(200, 1).http_cors("https://shop.example")`. `"*"` es para todos los sitios. Solo agrega encabezados a esta respuesta: para que otro sitio también pueda mandar algo, usá `web_allow_origin`. |
| <code id="fn-mime_type"><b>mime_type</b>(Str) <i>-&#62;</i> Str</code> | El `Content-Type` para el nombre de un archivo, según su final. `mime_type("a.css")` da `text/css; charset=utf-8`, y un final que no conoce, `application/octet-stream`. |
| <code id="fn-later"><b>later</b>(fn() <i>-&#62;</i> HtmlNode, HtmlNode) <i>-&#62;</i> HtmlNode</code> | Una parte de una página que tarda: `later(\|\| reviews(id), text("Un momento..."))`. La página se manda con la segunda en su lugar, y la primera llega cuando está lista. Fuera de una página se hace en el momento. En una [vista](/es/views/#partes-que-tardan) es `@later`. |
| <code id="fn-html_cached"><b>html_cached</b>(Str, Float, fn() <i>-&#62;</i> HtmlNode) <i>-&#62;</i> HtmlNode</code> | Hace una parte de una página y la guarda: `html_cached("menu", 60, \|\| menu())`. Durante esos segundos, la misma clave da la misma parte sin llamar a la función, para todos los visitantes. Se guardan hasta 64 MB, en memoria. En una [vista](/es/views/#partes-que-tardan) es `@cache`. |
| <code id="fn-html_forget"><b>html_forget</b>(Str)</code> | Saca la parte con esta clave de lo que guarda `html_cached`, así la próxima se hace de nuevo. Con una clave que no está no hace nada. |
| <code id="fn-service_run"><b>service_run</b>(Str, fn() <i>-&#62;</i> Bool)</code> | Llama a la función una y otra vez hasta que da false o alguien detiene el programa. Si Windows inició el programa como un servicio con este nombre, habla con el administrador de servicios; si no, corre en la terminal. |

## Servidores y sus visitantes

| Forma | Qué hace |
|---|---|
| <code id="fn-http_cookies"><b>http_cookies</b>(HttpRequest) <i>-&#62;</i> &#123;Str: Str&#125;</code> | Las cookies que mandó el navegador, en un mapa. De dos con el mismo nombre, la primera. Un visitante puede mandar cualquier cookie con cualquier valor, así que no prueba nada: quién inició sesión lo dice `session`. |
| <code id="fn-http_bearer"><b>http_bearer</b>(HttpRequest) <i>-&#62;</i> Option&#60;Str&#62;</code> | El token del encabezado `Authorization: Bearer ...`, o None si no hay o si el encabezado tiene otra forma. |
| <code id="fn-http_set_cookie"><b>http_set_cookie</b>(HttpResponse, Str, Str, Int) <i>-&#62;</i> HttpResponse</code> | La misma respuesta, que además guarda una cookie: `http_text(200, "ok").http_set_cookie("theme", "dark", 86400)`. El último número son los segundos que dura, y `0` la borra. Ningún script puede leerla, viaja solo por una conexión segura o a `localhost`, y no va con un formulario de otro sitio. Error R001 si el valor tiene espacios, comas, punto y coma o letras fuera de ASCII. |
| <code id="fn-web_allow_origin"><b>web_allow_origin</b>(Str)</code> | Deja que las páginas de otro sitio usen este servidor: leer respuestas, mandar pedidos que cambian algo y abrir WebSockets. `web_allow_origin("https://app.example.com")` antes de `web_serve`. `"*"` es para todos los sitios, y ahí un pedido con cookies no cuenta. Error R001 si la dirección tiene una ruta. |
| <code id="fn-random_token"><b>random_token</b>() <i>-&#62;</i> Str</code> | Un texto de 43 letras, dígitos, `-` y `_` que nadie puede adivinar, para claves de API y enlaces en mails. Guardá solo su `sha256()`, así una copia de los datos no abre nada. |
| <code id="fn-random_bytes"><b>random_bytes</b>(Int) <i>-&#62;</i> Bytes</code> | Esa cantidad de bytes al azar, hasta 1048576. `random_bytes(32).hex()` es una clave de 64 caracteres. |
| <code id="fn-password_hash"><b>password_hash</b>(Str) <i>-&#62;</i> Str</code> | Lo que se guarda en lugar de una contraseña, hecho con Argon2id. Cada vez es otro texto, y nadie puede volver atrás. Tarda unas centésimas de segundo a propósito. Error R001 con una contraseña vacía o de más de 1024 bytes. |
| <code id="fn-password_check"><b>password_check</b>(Str, Str) <i>-&#62;</i> Bool</code> | Si la contraseña es la que usó `password_hash` para hacer este texto. Para un nombre que no existe, pasale `""`: trabaja lo mismo y dice que no, así el tiempo no delata qué nombres existen. Error R001 si el texto no es un hash. |
| <code id="fn-hmac_sha256"><b>hmac_sha256</b>(Str, Str) <i>-&#62;</i> Str</code> | Un código en hexadecimal que solo puede hacer para este texto quien tiene la clave (HMAC con SHA-256). Los servicios firman así sus webhooks: comparalo con `same_secret`. Error R001 con una clave vacía. |
| <code id="fn-same_secret"><b>same_secret</b>(Str, Str) <i>-&#62;</i> Bool</code> | Si dos secretos son iguales. `==` se detiene en la primera letra distinta, y ese tiempo le dice a un visitante cuánto acertó. |
| <code id="fn-session_start"><b>session_start</b>(HttpRequest, HttpResponse, &#123;Str: Str&#125;, Int) <i>-&#62;</i> HttpResponse</code> | Inicia la sesión de alguien: `session_start(req, res, {"user": "7"}, 3600)` guarda el mapa en el servidor y le da al navegador una cookie con un número al azar. El último número son los segundos sin uso que la terminan, y 30 días la terminan siempre. Una sesión anterior de ese navegador se cierra. Todas terminan con el programa. Error R001 con más de 4096 bytes: guardá un id, y no los datos. |
| <code id="fn-session"><b>session</b>(HttpRequest) <i>-&#62;</i> Option&#60;&#123;Str: Str&#125;&#62;</code> | Lo que `session_start` guardó para este visitante, o None si no inició sesión o ya terminó. Está pensado para un guard: `if session(req).is_some() { None } else { Some(http_text(401, "sign in")) }`. |
| <code id="fn-session_end"><b>session_end</b>(HttpRequest, HttpResponse) <i>-&#62;</i> HttpResponse</code> | Cierra la sesión: termina en el servidor, y la respuesta borra la cookie. |
| <code id="fn-session_file"><b>session_file</b>(Str)</code> | Guarda las sesiones de `session_start` también en un archivo, para que un reinicio no le cierre la sesión a nadie: `session_file(".sessions")` antes de `web_serve`, con `needs write`. El archivo tiene el hash de cada token y nunca el token, y los datos de cada sesión tal como son, así que dejalo donde ningún visitante pueda pedirlo: `http_file` nunca manda un nombre que empieza con punto. Un solo programa usa el archivo a la vez, y al lado queda `.lock`. Error R010 después del primer `session_start`, con un segundo archivo o si otro programa lo tiene, y R004 si el archivo está dañado. Un `test` y un plan no lo tocan. |
| <code id="fn-jwt_sign"><b>jwt_sign</b>(T, Str, Int) <i>-&#62;</i> Str</code> | Un token firmado (JWT, HS256): `jwt_sign({iss: "https://api.example.com", aud: "shop", sub: "7"}, key, 900)`. Los claims son un mapa o un struct, y `iss` y `aud` tienen que estar. El último número son los segundos que vale, 30 días como mucho. Cualquiera puede leer un token, así que no pongas secretos ahí. Error R001 si la clave tiene menos de 32 caracteres: `random_token()` da una. |
| <code id="fn-jwt_check"><b>jwt_check</b>(Str, [Str], Str, Str) <i>-&#62;</i> Result&#60;Json, Str&#62;</code> | Los claims de un token de `jwt_sign`, o `Err` con el motivo por el que no vale: `jwt_check(token, [key], "https://api.example.com", "shop")`. Siempre mira la firma, quién lo hizo, para quién es y la hora. Con `[new_key, old_key]` valen los tokens de las dos. Error R001 si una clave es corta o no hay ninguna. |
| <code id="fn-jwt_from"><b>jwt_from</b>(Str, Str, Str, Str) <i>-&#62;</i> Result&#60;Json, Str&#62;</code> | Lo mismo para un token que firmó otro servicio: `jwt_from(token, "https://login.example.com/.well-known/jwks.json", issuer, audience)` con la dirección de sus claves públicas. Se guardan 10 minutos, y se piden de nuevo cuando llega una nueva. Necesita `net`. Error R001 si la dirección no es https, y R013 si no se pueden traer las claves. |
| <code id="fn-refresh_start"><b>refresh_start</b>(&#123;Str: Str&#125;, Int) <i>-&#62;</i> Str</code> | Un token al azar que se renueva: `refresh_start({"user": "7"}, 1209600)` guarda el mapa en el servidor, y el token vale esos segundos. Error R001 si son más de 4096 bytes o 30 días. |
| <code id="fn-refresh_next"><b>refresh_next</b>(Str) <i>-&#62;</i> Option&#60;(Str, &#123;Str: Str&#125;)&#62;</code> | El token siguiente y el mapa guardado, o None. Cada token sirve una vez. Si uno vuelve más tarde, alguien tiene una copia, así que termina todo ese inicio de sesión. Todos terminan cuando termina el programa. |
| <code id="fn-refresh_end"><b>refresh_end</b>(Str) <i>-&#62;</i> Bool</code> | Termina el inicio de sesión de este token, también con uno viejo. Dice si había uno. |
| <code id="fn-oidc_start"><b>oidc_start</b>(Str, Str, Str, Str) <i>-&#62;</i> HttpResponse</code> | Manda a un visitante a entrar con otro servicio (OpenID Connect): `oidc_start("https://accounts.google.com", client_id, "https://my.site/back", "email")` es la respuesta para la dirección del botón. El tercer texto es a dónde vuelve. Necesita `net` para los hosts del servicio. Error R001 si una dirección no es https, salvo esta computadora, y R013 si no se puede llegar al servicio. |
| <code id="fn-oidc_finish"><b>oidc_finish</b>(HttpRequest, Str) <i>-&#62;</i> Result&#60;Json, Str&#62;</code> | Para la dirección a la que vuelve: `oidc_finish(req, client_secret)` da quién es, según el servicio, o `Err` con el motivo por el que nadie entró. `who.sub` es lo que no cambia para una persona. Después iniciá una sesión con `session_start`. Necesita `net`. Error R013 si el servicio no acepta el secreto de la app. |
| <code id="fn-rate_limit"><b>rate_limit</b>(Str, Int, Int) <i>-&#62;</i> Bool</code> | Si algo se puede hacer una vez más. `rate_limit(f"signin {name}", 5, 300)` da true cinco veces seguidas, y después una por minuto. La clave dice qué se cuenta. Cuenta en la memoria de este programa. |

## Texto: Str

| Forma | Qué hace |
|---|---|
| <code id="fn-str-len">Str.<b>len</b>() <i>-&#62;</i> Int</code> | La cantidad de caracteres, no de bytes. `"añb".len()` da `3`; `"añb".bytes().len()` da `4`. |
| <code id="fn-str-is_empty">Str.<b>is_empty</b>() <i>-&#62;</i> Bool</code> | Dice si no tiene ningún carácter. Un texto con un espacio no está vacío: `" ".is_empty()` da `false`. |
| <code id="fn-str-lines">Str.<b>lines</b>() <i>-&#62;</i> [Str]</code> | Las líneas sin sus fines de línea. Un salto al final no agrega una línea vacía: `"a\nb\n".lines()` da `["a", "b"]`. De un texto vacío es `[]`. |
| <code id="fn-str-words">Str.<b>words</b>() <i>-&#62;</i> [Str]</code> | Las partes entre espacios, tabulaciones y saltos de línea, sin las vacías. `"  a  b ".words()` da `["a", "b"]`. |
| <code id="fn-str-chars">Str.<b>chars</b>() <i>-&#62;</i> [Str]</code> | Cada carácter como un Str. `"añ".chars()` da `["a", "ñ"]`. |
| <code id="fn-str-split">Str.<b>split</b>(Str) <i>-&#62;</i> [Str]</code> | Las partes entre un separador, con las vacías. `"a,,b".split(",")` da `["a", "", "b"]`, y un texto vacío da una parte vacía. Un separador vacío es error R004: usá `chars()`. |
| <code id="fn-str-split_once">Str.<b>split_once</b>(Str) <i>-&#62;</i> Option&#60;(Str, Str)&#62;</code> | Lo que está antes y después del primer separador, o None si no está. `"a=b=c".split_once("=")` da `Some(("a", "b=c"))`. |
| <code id="fn-str-trim">Str.<b>trim</b>() <i>-&#62;</i> Str</code> | Sin los espacios, tabulaciones y saltos de línea de las dos puntas. `" a b\n".trim()` da `"a b"`. |
| <code id="fn-str-trim_start">Str.<b>trim_start</b>() <i>-&#62;</i> Str</code> | Sin los espacios, tabulaciones y saltos de línea del comienzo. `"  a ".trim_start()` da `"a "`. |
| <code id="fn-str-trim_end">Str.<b>trim_end</b>() <i>-&#62;</i> Str</code> | Sin los espacios, tabulaciones y saltos de línea del final. `"  a \n".trim_end()` da `"  a"`. |
| <code id="fn-str-strip_prefix">Str.<b>strip_prefix</b>(Str) <i>-&#62;</i> Option&#60;Str&#62;</code> | Lo que sigue a este comienzo, o None si el texto empieza de otra manera. `"v1.2".strip_prefix("v")` da `Some("1.2")`. |
| <code id="fn-str-strip_suffix">Str.<b>strip_suffix</b>(Str) <i>-&#62;</i> Option&#60;Str&#62;</code> | Lo que está antes de este final, o None si el texto termina de otra manera. `"a.ts".strip_suffix(".ts")` da `Some("a")`. |
| <code id="fn-str-upper">Str.<b>upper</b>() <i>-&#62;</i> Str</code> | Todas las letras en mayúsculas, en cualquier idioma. `"añ".upper()` da `"AÑ"`. |
| <code id="fn-str-lower">Str.<b>lower</b>() <i>-&#62;</i> Str</code> | Todas las letras en minúsculas. Para comparar sin distinguir mayúsculas: `a.lower() == b.lower()`. |
| <code id="fn-str-contains">Str.<b>contains</b>(Str) <i>-&#62;</i> Bool</code> | Dice si este texto está en alguna parte. `"abc".contains("bc")` da `true`. Un texto vacío siempre está. Para una regex, usá `matches`. |
| <code id="fn-str-starts_with">Str.<b>starts_with</b>(Str) <i>-&#62;</i> Bool</code> | Dice si empieza con este texto. Para además sacar el comienzo, usá `strip_prefix`. |
| <code id="fn-str-ends_with">Str.<b>ends_with</b>(Str) <i>-&#62;</i> Bool</code> | Dice si termina con este texto. `"a.ts".ends_with(".ts")` da `true`. |
| <code id="fn-str-find">Str.<b>find</b>(Str) <i>-&#62;</i> Option&#60;Int&#62;</code> | La posición del primer lugar donde empieza este texto, contada en caracteres desde 0, o None. `"añb".find("b")` da `Some(2)`. |
| <code id="fn-str-replace">Str.<b>replace</b>(Str, Str) <i>-&#62;</i> Str</code> | Cambia cada lugar del texto viejo por el nuevo. Si el texto viejo no está, no cambia nada y no es un error. `"a-b-c".replace("-", "")` da `"abc"`. |
| <code id="fn-str-repeat">Str.<b>repeat</b>(Int) <i>-&#62;</i> Str</code> | El texto esta cantidad de veces. `"ab".repeat(3)` da `"ababab"`, y 0 veces es `""`. Un número negativo es error R002. |
| <code id="fn-str-int">Str.<b>int</b>() <i>-&#62;</i> Int</code> | El número entero que hay en el texto. Puede tener espacios alrededor y signo: `" +5 ".int()` da `5`. Cualquier otra cosa, como `"12kb"`, `"1.5"` o un texto vacío, es error R004. Para seguir sin él: `(try { t.int() }).or(0)`. |
| <code id="fn-str-float">Str.<b>float</b>() <i>-&#62;</i> Float</code> | El número que hay en el texto, también con exponente. `"1e3".float()` da `1000.0`. Una coma para los decimales es error R004. |
| <code id="fn-str-matches">Str.<b>matches</b>(Str) <i>-&#62;</i> Bool</code> | Dice si una regex coincide en alguna parte del texto. Escribí `^` y `$` para pedir el texto entero: `"a12".matches(r"\d")` da `true` y `"a12".matches(r"^\d+$")` da `false`. Una regex mal escrita es error R004. |
| <code id="fn-str-captures">Str.<b>captures</b>(Str) <i>-&#62;</i> Option&#60;[Str]&#62;</code> | La primera coincidencia de una regex: el elemento 0 es todo lo que coincidió, y siguen los grupos. `"v1.20".captures(r"(\d+)\.(\d+)")` da `Some(["1.20", "1", "20"])`. None si no coincide, y `""` para un grupo que no participó. |
| <code id="fn-str-find_all">Str.<b>find_all</b>(Str) <i>-&#62;</i> [Str]</code> | Todas las coincidencias de una regex, de izquierda a derecha. `"a1 b22".find_all(r"\d+")` da `["1", "22"]`, y una lista vacía si no hay ninguna. Da cada coincidencia entera y no sus grupos. |
| <code id="fn-str-replace_re">Str.<b>replace_re</b>(Str, Str) <i>-&#62;</i> Str</code> | Cambia cada coincidencia de una regex por un texto nuevo, donde `$1` es un grupo, `$0` toda la coincidencia y `$$` un signo pesos. Escribí `${1}` si sigue una letra o un dígito. `"a-b".replace_re(r"(\w)-(\w)", "$2-$1")` da `"b-a"`. |
| <code id="fn-str-bytes">Str.<b>bytes</b>() <i>-&#62;</i> Bytes</code> | Los bytes del texto en UTF-8. `"ñ".bytes().len()` da `2`. |
| <code id="fn-str-sha256">Str.<b>sha256</b>() <i>-&#62;</i> Str</code> | El SHA-256 del texto en UTF-8, en hexadecimal con minúsculas. `"a".sha256()[..8]` da `"ca978112"`. |
| <code id="fn-str-base64">Str.<b>base64</b>() <i>-&#62;</i> Str</code> | El texto en UTF-8 como Base64. `"hi".base64()` da `"aGk="`. |
| <code id="fn-str-unbase64">Str.<b>unbase64</b>() <i>-&#62;</i> Bytes</code> | Los bytes que hay detrás de un texto en Base64. También lee la forma para direcciones, con `-` y `_`, y un texto sin `=` al final. Cualquier otra cosa es error R004. `"aGk=".unbase64().text()` da `"hi"`. |
| <code id="fn-str-url_encode">Str.<b>url_encode</b>() <i>-&#62;</i> Str</code> | El texto como una sola parte de una ruta o de una consulta, así no puede agregar otra: solo quedan letras, dígitos y `- _ . ~`, y los demás bytes de su UTF-8 se escriben con `%` y 2 dígitos. `"a b&c".url_encode()` da `"a%20b%26c"`. En una [vista](/es/views/) pasa solo. |
| <code id="fn-str-unhex">Str.<b>unhex</b>() <i>-&#62;</i> Bytes</code> | Los bytes que hay detrás de un texto en hexadecimal, con 2 dígitos por cada uno, en minúscula o mayúscula. Los espacios y saltos de línea entre bytes se saltean. `"6869".unhex().text()` da `"hi"`. Cualquier otra cosa es error R004, también un `0x` al principio. |
| <code id="fn-str-json">Str.<b>json</b>() <i>-&#62;</i> T</code> | Lee JSON como el tipo que le pidas, o como Json. `"[1, 2]".json::<[Int]>()` da `[1, 2]`. Un campo que falta, un valor de otra clase y un texto que no es JSON son error R004, con la ruta o la línea. Los campos que el tipo no tiene se ignoran. Los comentarios, una coma al final y una clave repetida se rechazan. |
| <code id="fn-str-jsonl">Str.<b>jsonl</b>() <i>-&#62;</i> [T]</code> | Lee un valor JSON de cada línea y saltea las vacías. `"1\n\n2\n".jsonl::<Int>()` da `[1, 2]`. Error R004 con el número de la línea. Un texto vacío da una lista vacía. |
| <code id="fn-str-yaml">Str.<b>yaml</b>() <i>-&#62;</i> T</code> | Lee un documento YAML 1.2, como un tipo o como Json. Ahí `no`, `007` y las fechas son texto, y no otros valores. Funcionan las anclas y `<<`; un segundo documento, más de 256 niveles y más de 10 millones de valores son error R004. Un texto vacío es null. |
| <code id="fn-str-toml">Str.<b>toml</b>() <i>-&#62;</i> T</code> | Lee TOML, como un tipo o como Json. Las fechas pasan a texto. `"port = 80".toml().port.int()` da `80`. Para cambiar un valor y conservar los comentarios del archivo, usá `edit`. |
| <code id="fn-str-obj">Str.<b>obj</b>() <i>-&#62;</i> Obj</code> | Lee la forma de un modelo 3D desde el texto de un archivo OBJ: `read("ship.obj").obj()` es `Obj {points, materials, uvs}`, con tres puntos y un nombre de material por triángulo, listo para `gl_mesh`. `uvs` tiene el lugar de cada punto en una imagen, para `gl_textured_mesh`, y queda vacío si alguna punta no nombra ninguno. El archivo de materiales y las direcciones para la luz se pasan por alto. Una cara con más puntas se corta alrededor de la primera. Error R004 con el número de línea. |
| <code id="fn-str-csv">Str.<b>csv</b>() <i>-&#62;</i> [T]</code> | Lee CSV con comas y encabezado. Sin un tipo, cada fila es un mapa de textos: `"a,b\n1,2\n".csv()[0]["b"]` da `"2"`. Con `csv::<Row>()`, cada campo se lee como el tipo del campo de ese nombre, y uno vacío es None o `""`. Error R004 si una fila tiene otra cantidad de campos, falta una columna o un valor no corresponde. Un texto vacío da una lista vacía. |

## Int

| Forma | Qué hace |
|---|---|
| <code id="fn-int-abs">Int.<b>abs</b>() <i>-&#62;</i> Int</code> | El número sin su signo. `(-3).abs()` da `3`. Sin los paréntesis, `-3.abs()` da `-3`, porque el método va antes que el signo. |
| <code id="fn-int-pow">Int.<b>pow</b>(Int) <i>-&#62;</i> Int</code> | El número elevado a una potencia. `2.pow(10)` da `1024`. Una potencia negativa, o un resultado que no entra en 64 bits, es error R001. |
| <code id="fn-int-float">Int.<b>float</b>() <i>-&#62;</i> Float</code> | El mismo número como Float. `3.float()` da `3.0`. Casi nunca hace falta, porque un Int pasa a Float al lado de otro Float. |
| <code id="fn-int-bit_and">Int.<b>bit_and</b>(Int) <i>-&#62;</i> Int</code> | Los bits que tienen los dos números. `0b1100.bit_and(0b1010)` da `8`, y `flags.bit_and(4) != 0` pregunta por un solo indicador. No hay un operador `&` para esto. |
| <code id="fn-int-bit_or">Int.<b>bit_or</b>(Int) <i>-&#62;</i> Int</code> | Los bits que tiene al menos uno de los números. `0b1100.bit_or(0b1010)` da `14`. |
| <code id="fn-int-bit_xor">Int.<b>bit_xor</b>(Int) <i>-&#62;</i> Int</code> | Los bits que tiene solo uno de los números. `0b1100.bit_xor(0b1010)` da `6`. |
| <code id="fn-int-bit_not">Int.<b>bit_not</b>() <i>-&#62;</i> Int</code> | Cada uno de los 64 bits al revés, que es `-x - 1`. `0.bit_not()` da `-1`. Para quedarse en 32 bits: `x.bit_xor(0xffffffff)`. |
| <code id="fn-int-shl">Int.<b>shl</b>(Int) <i>-&#62;</i> Int</code> | Corre los bits a la izquierda de 0 a 63 lugares, que es `x * 2.pow(n)`. `1.shl(10)` da `1024`. Un resultado que no entra en 64 bits es error R001, y también otra cantidad de lugares. `x.wrapping_mul(1.shl(n))` descarta los bits de arriba. |
| <code id="fn-int-shr">Int.<b>shr</b>(Int) <i>-&#62;</i> Int</code> | Corre los bits a la derecha de 0 a 63 lugares y conserva el signo, así que divide y redondea hacia abajo. `1000.shr(3)` da `125` y `(-5).shr(1)` da `-3`. Para que entren ceros por la izquierda, `x.shr(1).bit_and(0x7fffffffffffffff)` corre 1 lugar. Error R001 con otra cantidad de lugares. |
| <code id="fn-int-wrapping_add">Int.<b>wrapping_add</b>(Int) <i>-&#62;</i> Int</code> | La suma sin los bits que pasan de 64, para hashes y sumas de control, donde `+` sería error R001. `0x7fffffffffffffff.wrapping_add(1)` da `-9223372036854775808`. Una resta es `x.wrapping_add(-y)`. |
| <code id="fn-int-wrapping_mul">Int.<b>wrapping_mul</b>(Int) <i>-&#62;</i> Int</code> | El producto sin los bits que pasan de 64, para hashes. Un paso de FNV-1a es `h.bit_xor(b).wrapping_mul(0x100000001b3)`. |
| <code id="fn-int-bytes_be">Int.<b>bytes_be</b>(Int) <i>-&#62;</i> Bytes</code> | `n.bytes_be(size)` escribe el número en 1 a 8 bytes, con la parte más grande primero. `258.bytes_be(2).hex()` da `"0102"`. Un número negativo se escribe en complemento a dos: `(-1).bytes_be(2).hex()` da `"ffff"`, que `int_be` lee como `65535`. Error R001 si no entra. Las partes de un archivo se unen con `+`. |
| <code id="fn-int-bytes_le">Int.<b>bytes_le</b>(Int) <i>-&#62;</i> Bytes</code> | Como `bytes_be`, con la parte más chica primero. `258.bytes_le(4).hex()` da `"02010000"`. |

## Float

| Forma | Qué hace |
|---|---|
| <code id="fn-float-abs">Float.<b>abs</b>() <i>-&#62;</i> Float</code> | El número sin su signo. `(-1.5).abs()` da `1.5`. |
| <code id="fn-float-sqrt">Float.<b>sqrt</b>() <i>-&#62;</i> Float</code> | La raíz cuadrada. `9.0.sqrt()` da `3.0`. La de un número negativo es `NaN`, y no un error. |
| <code id="fn-float-pow">Float.<b>pow</b>(Float) <i>-&#62;</i> Float</code> | El número elevado a una potencia, que puede tener decimales. `9.0.pow(0.5)` da `3.0`. Un resultado demasiado grande es `inf`. |
| <code id="fn-float-sin">Float.<b>sin</b>() <i>-&#62;</i> Float</code> | El seno de un ángulo en radianes: `1.0.sin()` da `0.8414709848078965`. Desde grados: `(a * 3.141592653589793 / 180).sin()`. El de `inf` es `NaN`, y no un error. El resultado tiene los mismos dígitos en todos los sistemas. |
| <code id="fn-float-cos">Float.<b>cos</b>() <i>-&#62;</i> Float</code> | El coseno de un ángulo en radianes. `0.0.cos()` da `1.0`. Como en `sin`, el de `inf` es `NaN`, y los dígitos son los mismos en todos los sistemas. |
| <code id="fn-float-tan">Float.<b>tan</b>() <i>-&#62;</i> Float</code> | La tangente de un ángulo en radianes. `1.0.tan()` da `1.5574077246549023`. Como en `sin`, la de `inf` es `NaN`, y los dígitos son los mismos en todos los sistemas. |
| <code id="fn-float-atan2">Float.<b>atan2</b>(Float) <i>-&#62;</i> Float</code> | El ángulo desde el centro hasta el punto (x, y) en radianes, de -pi a pi, con y antes del punto: `1.0.atan2(-1.0)` da `2.356194490192345`, que son 135 grados. No se divide nada, así que x puede ser 0. El arco tangente de un solo número es `x.atan2(1.0)`. Los dígitos son los mismos en todos los sistemas. |
| <code id="fn-float-ln">Float.<b>ln</b>() <i>-&#62;</i> Float</code> | El logaritmo natural. `2.0.ln()` da `0.6931471805599453`. El de 0 es `-inf` y el de un número negativo es `NaN`, sin error. Con otra base: `x.ln() / b.ln()`. Los dígitos son los mismos en todos los sistemas. |
| <code id="fn-float-log2">Float.<b>log2</b>() <i>-&#62;</i> Float</code> | El logaritmo en base 2. `8.0.log2()` da `3.0`, y es exacto para toda potencia de 2. En lo demás, como `ln`. |
| <code id="fn-float-log10">Float.<b>log10</b>() <i>-&#62;</i> Float</code> | El logaritmo en base 10. `1000.0.log10()` da `3.0`, exacto para las potencias de 10 hasta 10^22. En lo demás, como `ln`. |
| <code id="fn-float-exp">Float.<b>exp</b>() <i>-&#62;</i> Float</code> | El número e elevado a esta potencia. `1.0.exp()` da `2.718281828459045`. Un resultado demasiado grande es `inf`. Los dígitos son los mismos en todos los sistemas. |
| <code id="fn-float-bytes_be">Float.<b>bytes_be</b>(Int) <i>-&#62;</i> Bytes</code> | `x.bytes_be(size)` escribe el número en 4 u 8 bytes, como dice IEEE 754, con el signo primero. `1.5.bytes_be(4).hex()` da `"3fc00000"`. En 4 bytes es el número más cercano que entra en ellos. Error R001 si es demasiado grande para ellos, R004 con otro tamaño. |
| <code id="fn-float-bytes_le">Float.<b>bytes_le</b>(Int) <i>-&#62;</i> Bytes</code> | Como `bytes_be`, en el otro orden. `1.5.bytes_le(4).hex()` da `"0000c03f"`. |
| <code id="fn-float-floor">Float.<b>floor</b>() <i>-&#62;</i> Int</code> | Hacia abajo, a un número entero. `(-1.5).floor()` da `-2`. Error R001 con `NaN` y con lo que no entra en un Int. |
| <code id="fn-float-ceil">Float.<b>ceil</b>() <i>-&#62;</i> Int</code> | Hacia arriba, a un número entero. `1.2.ceil()` da `2`. Error R001 como en `floor`. |
| <code id="fn-float-round">Float.<b>round</b>() <i>-&#62;</i> Int</code> | Al número entero más cercano, y desde la mitad hacia afuera del cero. `2.5.round()` da `3` y `(-2.5).round()` da `-3`. Para decimales, usá `fixed` o `f"{x:.2}"`. Error R001 como en `floor`. |
| <code id="fn-float-fixed">Float.<b>fixed</b>(Int) <i>-&#62;</i> Str</code> | Un texto con esta cantidad exacta de decimales, de 0 a 1000. `3.14159.fixed(2)` da `"3.14"` y `2.0.fixed(0)` da `"2"`. |

## Bytes

| Forma | Qué hace |
|---|---|
| <code id="fn-bytes-len">Bytes.<b>len</b>() <i>-&#62;</i> Int</code> | La cantidad de bytes. Se corta una parte como con una lista: `b[..4]`. |
| <code id="fn-bytes-text">Bytes.<b>text</b>() <i>-&#62;</i> Str</code> | Los bytes leídos como UTF-8. Error R004 si no son válidos, con el lugar del primero que falla. |
| <code id="fn-bytes-sha256">Bytes.<b>sha256</b>() <i>-&#62;</i> Str</code> | El SHA-256 en hexadecimal, 64 letras minúsculas y dígitos. De un archivo: `read_bytes(path).sha256()`. |
| <code id="fn-bytes-base64">Bytes.<b>base64</b>() <i>-&#62;</i> Str</code> | Los bytes en Base64 con el alfabeto habitual, con `=` al final. `"hi".bytes().base64()` da `"aGk="`. |
| <code id="fn-bytes-get">Bytes.<b>get</b>(Int) <i>-&#62;</i> Option&#60;Int&#62;</code> | El byte de esa posición como un Int de 0 a 255, o None si no está. Las posiciones empiezan en 0. `"hi".bytes().get(0)` da `Some(104)`. |
| <code id="fn-bytes-list">Bytes.<b>list</b>() <i>-&#62;</i> [Int]</code> | Cada byte como un Int de 0 a 255. `"hi".bytes().list()` da `[104, 105]`. Error R004 con más de 10 millones de bytes. |
| <code id="fn-bytes-hex">Bytes.<b>hex</b>() <i>-&#62;</i> Str</code> | Los bytes en hexadecimal, con 2 letras minúsculas o dígitos por cada uno. `"hi".bytes().hex()` da `"6869"`. |
| <code id="fn-bytes-int_be">Bytes.<b>int_be</b>(Int, Int) <i>-&#62;</i> Int</code> | `b.int_be(at, size)` lee el número sin signo que hay en `size` bytes, de 1 a 8, desde la posición `at`, con la parte más grande primero. `"AQI=".unbase64().int_be(0, 2)` da `258`. Error R002 si se pasa del final, R001 si 8 bytes son más de lo que entra en un Int. |
| <code id="fn-bytes-int_le">Bytes.<b>int_le</b>(Int, Int) <i>-&#62;</i> Int</code> | Como `int_be`, con la parte más chica primero. `"AQI=".unbase64().int_le(0, 2)` da `513`. |
| <code id="fn-bytes-float_be">Bytes.<b>float_be</b>(Int, Int) <i>-&#62;</i> Float</code> | `b.float_be(at, size)` lee el Float que hay en 4 u 8 bytes desde la posición `at`, con el signo primero. `"3fc00000".unhex().float_be(0, 4)` da `1.5`. Error R002 si pasa el final, R004 con otro tamaño. |
| <code id="fn-bytes-float_le">Bytes.<b>float_le</b>(Int, Int) <i>-&#62;</i> Float</code> | Como `float_be`, en el otro orden. `"0000c03f".unhex().float_le(0, 4)` da `1.5`. |

## Json

| Forma | Qué hace |
|---|---|
| <code id="fn-json-get">Json.<b>get</b>(Str) <i>-&#62;</i> Option&#60;Json&#62;</code> | Un campo como Option: None si no está o es null. Error R004 si el Json no es un objeto. `j.get("port").map(\|p\| p.int()).or(80)`. |
| <code id="fn-json-has">Json.<b>has</b>(Str) <i>-&#62;</i> Bool</code> | Dice si hay un campo con este nombre. Un campo que es null cuenta como presente, a diferencia de `get`. |
| <code id="fn-json-keys">Json.<b>keys</b>() <i>-&#62;</i> [Str]</code> | Los nombres de los campos, en el orden de los datos. Error R004 si el Json no es un objeto. |
| <code id="fn-json-list">Json.<b>list</b>() <i>-&#62;</i> [Json]</code> | Los elementos de una lista, cada uno como Json. Error R004 si no es una lista. `for x in j` funciona sin esto. |
| <code id="fn-json-str">Json.<b>str</b>() <i>-&#62;</i> Str</code> | El texto que contiene. Error R004 si es otra cosa, también un número: `str(j)` da el texto de cualquier valor. |
| <code id="fn-json-int">Json.<b>int</b>() <i>-&#62;</i> Int</code> | El número entero que contiene. Error R004 si es otra cosa. `1.0` no es un entero acá: usá `.float()`. |
| <code id="fn-json-float">Json.<b>float</b>() <i>-&#62;</i> Float</code> | El número que contiene, entero o no. Error R004 si es otra cosa. |
| <code id="fn-json-bool">Json.<b>bool</b>() <i>-&#62;</i> Bool</code> | El `true` o `false` que contiene. Error R004 si es otra cosa, también 0, 1 y los textos. |
| <code id="fn-json-is_null">Json.<b>is_null</b>() <i>-&#62;</i> Bool</code> | Dice si es null. Un campo que no está ya es un error antes de esto: para los dos casos, usá `j.get("a").is_none()`. |
| <code id="fn-json-to">Json.<b>to</b>() <i>-&#62;</i> T</code> | El Json como un tipo, con las reglas de `json::<T>()`: `j.to::<Row>()`. Error R004 con la ruta de lo que no corresponde. |
| <code id="fn-json-set">Json.<b>set</b>(Str, Json)</code> | Agrega un campo o reemplaza su valor, que conserva su lugar. `j.set("port", 80)` es lo mismo que `j["port"] = 80`. Error R004 si el Json no es un objeto. Cambia la variable. |
| <code id="fn-json-remove">Json.<b>remove</b>(Str) <i>-&#62;</i> Bool</code> | Saca un campo y dice si estaba. Los otros campos conservan su orden. Error R004 si el Json no es un objeto. Cambia la variable. |

## Listas: [T]

| Forma | Qué hace |
|---|---|
| <code id="fn-list-csv">[T].<b>csv</b>() <i>-&#62;</i> Str</code> | Registros como CSV: un encabezado con los nombres y una línea para cada uno. Los campos con una coma, una comilla o un salto de línea van entre comillas, y None queda vacío. `[{a: 1, b: "x"}].csv()` da `"a,b\n1,x\n"`. De una lista vacía es `""`. Los campos con listas o registros los rechaza el verificador. |
| <code id="fn-list-len">[T].<b>len</b>() <i>-&#62;</i> Int</code> | La cantidad de elementos. Para contar solo algunos, usá `count`. |
| <code id="fn-list-is_empty">[T].<b>is_empty</b>() <i>-&#62;</i> Bool</code> | Dice si no tiene elementos. |
| <code id="fn-list-first">[T].<b>first</b>() <i>-&#62;</i> Option&#60;T&#62;</code> | El primer elemento, o None si la lista está vacía. `[5, 6].first()` da `Some(5)`. |
| <code id="fn-list-last">[T].<b>last</b>() <i>-&#62;</i> Option&#60;T&#62;</code> | El último elemento, o None si la lista está vacía. `xs[-1]` es lo mismo con error R002 en lugar de None. |
| <code id="fn-list-get">[T].<b>get</b>(Int) <i>-&#62;</i> Option&#60;T&#62;</code> | El elemento de una posición, o None si no está. Las posiciones negativas cuentan desde el final: `[5, 6].get(-1)` da `Some(6)`. |
| <code id="fn-list-contains">[T].<b>contains</b>(T) <i>-&#62;</i> Bool</code> | Dice si contiene un elemento igual. Para una condición, usá `any`. |
| <code id="fn-list-index_of">[T].<b>index_of</b>(T) <i>-&#62;</i> Option&#60;Int&#62;</code> | La posición del primer elemento igual, o None. Para una condición, usá `position`. |
| <code id="fn-list-take">[T].<b>take</b>(Int) <i>-&#62;</i> [T]</code> | Los primeros elementos, como máximo esta cantidad. `[1, 2, 3].take(2)` da `[1, 2]`. Si pedís más de los que hay, son todos; un número negativo es error R002. |
| <code id="fn-list-skip">[T].<b>skip</b>(Int) <i>-&#62;</i> [T]</code> | Todos menos los primeros. `[1, 2, 3].skip(1)` da `[2, 3]`. Si salteás más de los que hay, la lista queda vacía; un número negativo es error R002. |
| <code id="fn-list-rev">[T].<b>rev</b>() <i>-&#62;</i> [T]</code> | Una copia en el orden contrario. `[1, 2, 3].rev()` da `[3, 2, 1]`. |
| <code id="fn-list-sort">[T].<b>sort</b>() <i>-&#62;</i> [T]</code> | Una copia ordenada de menor a mayor; la lista en sí no cambia. Sirve para números, textos, Bool, y tuplas y listas de estos. Para registros usá `sort_by`, y para el orden contrario agregá `.rev()`. `NaN` va después de cualquier otro Float. |
| <code id="fn-list-unique">[T].<b>unique</b>() <i>-&#62;</i> [T]</code> | Sin elementos repetidos; queda el primero de cada uno, en su lugar. `[2, 1, 2].unique()` da `[2, 1]`. La lista no necesita estar ordenada. |
| <code id="fn-list-flatten">[[T]].<b>flatten</b>() <i>-&#62;</i> [T]</code> | Los elementos de las listas que hay en una lista, un solo nivel. `[[1], [2, 3], [4]].flatten()` da `[1, 2, 3, 4]`. |
| <code id="fn-list-bytes">[Int].<b>bytes</b>() <i>-&#62;</i> Bytes</code> | Bytes a partir de una lista de números de 0 a 255. `[104, 105].bytes().text()` da `"hi"`. Otro número es error R001. Para empezar con Bytes vacíos: `"".bytes()`. |
| <code id="fn-list-join">[Str].<b>join</b>(Str) <i>-&#62;</i> Str</code> | Un texto a partir de varios, con un separador entre ellos. `["a", "b"].join(", ")` da `"a, b"`. De una lista vacía es `""`. Para números, primero `.map(\|n\| str(n))`. |
| <code id="fn-list-sum">[T].<b>sum</b>() <i>-&#62;</i> T</code> | La suma de los elementos. `[1, 2, 3].sum()` da `6`, y 0 si la lista está vacía. Una suma que no entra en un Int es error R001. De un campo: `rows.map(\|r\| r.size).sum()`. |
| <code id="fn-list-min">[T].<b>min</b>() <i>-&#62;</i> Option&#60;T&#62;</code> | El elemento más chico, o None si la lista está vacía. `[3, 1, 2].min()` da `Some(1)`. |
| <code id="fn-list-max">[T].<b>max</b>() <i>-&#62;</i> Option&#60;T&#62;</code> | El elemento más grande, o None si la lista está vacía. `[3, 1, 2].max()` da `Some(3)`. |
| <code id="fn-list-zip">[T].<b>zip</b>([U]) <i>-&#62;</i> [(T, U)]</code> | Pares de los elementos que están en la misma posición, tantos como tenga la lista más corta. `[1, 2].zip(["a", "b", "c"])` da `[(1, "a"), (2, "b")]`. |
| <code id="fn-list-enumerate">[T].<b>enumerate</b>() <i>-&#62;</i> [(Int, T)]</code> | Cada elemento con su posición, desde 0. `["a", "b"].enumerate()` da `[(0, "a"), (1, "b")]`. En un bucle: `for (i, x) in xs.enumerate()`. |
| <code id="fn-list-chunks">[T].<b>chunks</b>(Int) <i>-&#62;</i> [[T]]</code> | Listas de esta cantidad de elementos; la última lleva el resto. `[1, 2, 3].chunks(2)` da `[[1, 2], [3]]`. Un tamaño menor que 1 es error R002. |
| <code id="fn-list-to_map">[(K, V)].<b>to_map</b>() <i>-&#62;</i> &#123;K: V&#125;</code> | Un mapa a partir de pares de clave y valor. `[("a", 1), ("b", 2)].to_map()` da `{"a": 1, "b": 2}`. Si una clave está dos veces, queda el último valor. |
| <code id="fn-list-push">[T].<b>push</b>(T)</code> | Agrega un elemento al final. No devuelve nada, así que va solo, como una sentencia. Cambia la variable. |
| <code id="fn-list-pop">[T].<b>pop</b>() <i>-&#62;</i> Option&#60;T&#62;</code> | Saca el último elemento y lo da, o None si la lista está vacía. Cambia la variable. |
| <code id="fn-list-insert">[T].<b>insert</b>(Int, T)</code> | Pone un elemento antes del que está en esta posición; si la posición es el largo de la lista, va al final. Cualquier otra posición que no existe es error R002. Cambia la variable. |
| <code id="fn-list-remove">[T].<b>remove</b>(Int) <i>-&#62;</i> T</code> | Saca el elemento de una posición y lo da. Las posiciones negativas cuentan desde el final. Error R002 si no está. Para sacar por valor, usá `filter`. Cambia la variable. |
| <code id="fn-list-extend">[T].<b>extend</b>([T])</code> | Agrega al final todos los elementos de otra lista. Para una lista nueva, `xs + ys` hace lo mismo. Cambia la variable. |
| <code id="fn-list-map">[T].<b>map</b>(fn(T) <i>-&#62;</i> U) <i>-&#62;</i> [U]</code> | Una lista con el resultado de la función para cada elemento, en el mismo orden. `[1, 2].map(\|n\| n * 10)` da `[10, 20]`. |
| <code id="fn-list-par_map">[T].<b>par_map</b>(fn(T) <i>-&#62;</i> U) <i>-&#62;</i> [U]</code> | Como `map`, con varios elementos a la vez en hasta 16 hilos, para trabajo lento como `get` o `exec`. Los resultados van en el orden de la lista. Si fallan algunos, el error es el del primero de ellos en la lista. Las funciones que cambian archivos se ejecutan de a una. |
| <code id="fn-list-filter">[T].<b>filter</b>(fn(T) <i>-&#62;</i> Bool) <i>-&#62;</i> [T]</code> | Los elementos para los que la función da true. `[1, 2, 3].filter(\|n\| n > 1)` da `[2, 3]`. |
| <code id="fn-list-filter_map">[T].<b>filter_map</b>(fn(T) <i>-&#62;</i> Option&#60;U&#62;) <i>-&#62;</i> [U]</code> | Map y filter en uno: conserva lo que hay en cada `Some` y deja afuera los None. `["a1", "b"].filter_map(\|t\| t.strip_prefix("a"))` da `["1"]`. |
| <code id="fn-list-flat_map">[T].<b>flat_map</b>(fn(T) <i>-&#62;</i> [U]) <i>-&#62;</i> [U]</code> | Map con una función que da una lista, y todas esas listas como una sola. `["a b", "c"].flat_map(\|t\| t.words())` da `["a", "b", "c"]`. |
| <code id="fn-list-each">[T].<b>each</b>(fn(T) <i>-&#62;</i> U)</code> | Llama a la función con cada elemento y no devuelve nada. La función no puede cambiar variables de afuera: para eso, usá `for`. |
| <code id="fn-list-fold">[T].<b>fold</b>(U, fn(U, T) <i>-&#62;</i> U) <i>-&#62;</i> U</code> | Recorre la lista con un valor: la función recibe el valor hasta ahí y el elemento, y da el valor siguiente. `[1, 2, 3].fold(10, \|sum, n\| sum + n)` da `16`. De una lista vacía es el primer valor. |
| <code id="fn-list-any">[T].<b>any</b>(fn(T) <i>-&#62;</i> Bool) <i>-&#62;</i> Bool</code> | Dice si la función da true para al menos un elemento. Se detiene en el primero, y es false con una lista vacía. |
| <code id="fn-list-all">[T].<b>all</b>(fn(T) <i>-&#62;</i> Bool) <i>-&#62;</i> Bool</code> | Dice si la función da true para todos los elementos. Se detiene en el primer false, y es true con una lista vacía. |
| <code id="fn-list-find">[T].<b>find</b>(fn(T) <i>-&#62;</i> Bool) <i>-&#62;</i> Option&#60;T&#62;</code> | El primer elemento para el que la función da true, o None. `[1, 5, 7].find(\|n\| n > 3)` da `Some(5)`. |
| <code id="fn-list-position">[T].<b>position</b>(fn(T) <i>-&#62;</i> Bool) <i>-&#62;</i> Option&#60;Int&#62;</code> | La posición del primer elemento para el que la función da true, o None. `[1, 5, 7].position(\|n\| n > 3)` da `Some(1)`. |
| <code id="fn-list-count">[T].<b>count</b>(fn(T) <i>-&#62;</i> Bool) <i>-&#62;</i> Int</code> | Para cuántos elementos la función da true. `[1, 5, 7].count(\|n\| n > 3)` da `2`. |
| <code id="fn-list-sort_by">[T].<b>sort_by</b>(fn(T) <i>-&#62;</i> U) <i>-&#62;</i> [T]</code> | Una copia ordenada por una clave, de menor a mayor. `["ccc", "a", "bb"].sort_by(\|t\| t.len())` da `["a", "bb", "ccc"]`. Los elementos con la misma clave conservan su orden. Para que los números grandes vayan primero usá `-r.size`, y para dos claves, una tupla: `(r.kind, r.name)`. |
| <code id="fn-list-min_by">[T].<b>min_by</b>(fn(T) <i>-&#62;</i> U) <i>-&#62;</i> Option&#60;T&#62;</code> | El elemento con la clave más chica, o None si la lista está vacía. Si hay varios, el primero. `["ccc", "a"].min_by(\|t\| t.len())` da `Some("a")`. |
| <code id="fn-list-max_by">[T].<b>max_by</b>(fn(T) <i>-&#62;</i> U) <i>-&#62;</i> Option&#60;T&#62;</code> | El elemento con la clave más grande, o None si la lista está vacía. Si hay varios, el primero: `["a", "bb", "cc"].max_by(\|t\| t.len())` da `Some("bb")`. |
| <code id="fn-list-group_by">[T].<b>group_by</b>(fn(T) <i>-&#62;</i> K) <i>-&#62;</i> &#123;K: [T]&#125;</code> | Un mapa de cada clave a la lista de sus elementos. Las claves van en el orden en que aparecen. `[1, 2, 3].group_by(\|n\| n % 2)` da `{1: [1, 3], 0: [2]}`. |
| <code id="fn-list-partition">[T].<b>partition</b>(fn(T) <i>-&#62;</i> Bool) <i>-&#62;</i> ([T], [T])</code> | Dos listas: los elementos para los que la función da true, y los demás. `[1, 2, 3].partition(\|n\| n > 1)` da `([2, 3], [1])`. |

## Mapas: {K: V}

| Forma | Qué hace |
|---|---|
| <code id="fn-map-len">&#123;K: V&#125;.<b>len</b>() <i>-&#62;</i> Int</code> | La cantidad de claves. |
| <code id="fn-map-is_empty">&#123;K: V&#125;.<b>is_empty</b>() <i>-&#62;</i> Bool</code> | Dice si no tiene claves. |
| <code id="fn-map-get">&#123;K: V&#125;.<b>get</b>(K) <i>-&#62;</i> Option&#60;V&#62;</code> | El valor de una clave, o None si la clave no está. `m[k]` es lo mismo con error R002 en lugar de None. Para contar: `m[w] = m.get(w).or(0) + 1`. |
| <code id="fn-map-has">&#123;K: V&#125;.<b>has</b>(K) <i>-&#62;</i> Bool</code> | Dice si la clave está. `{"a": 1}.has("b")` da `false`. |
| <code id="fn-map-keys">&#123;K: V&#125;.<b>keys</b>() <i>-&#62;</i> [K]</code> | Todas las claves en el orden en que llegaron. Para otro orden: `m.keys().sort()`. |
| <code id="fn-map-values">&#123;K: V&#125;.<b>values</b>() <i>-&#62;</i> [V]</code> | Todos los valores en el orden de sus claves. |
| <code id="fn-map-pairs">&#123;K: V&#125;.<b>pairs</b>() <i>-&#62;</i> [(K, V)]</code> | Cada clave con su valor, como tuplas. `{"a": 1}.pairs()` da `[("a", 1)]`. Por el valor más grande: `m.pairs().sort_by(\|(k, v)\| -v)`. |
| <code id="fn-map-insert">&#123;K: V&#125;.<b>insert</b>(K, V)</code> | Agrega una clave con su valor, o reemplaza el valor, que conserva su lugar. Es lo mismo que `m[k] = v`. Cambia la variable. |
| <code id="fn-map-remove">&#123;K: V&#125;.<b>remove</b>(K) <i>-&#62;</i> Option&#60;V&#62;</code> | Saca una clave y da su valor, o None si no estaba. Las otras claves conservan su orden. Cambia la variable. |

## Option

| Forma | Qué hace |
|---|---|
| <code id="fn-option-is_some">Option&#60;T&#62;.<b>is_some</b>() <i>-&#62;</i> Bool</code> | Dice si hay un valor. Para además usar el valor, `if let Some(x) = o { ... }` es más corto. |
| <code id="fn-option-is_none">Option&#60;T&#62;.<b>is_none</b>() <i>-&#62;</i> Bool</code> | Dice si no hay un valor. |
| <code id="fn-option-or">Option&#60;T&#62;.<b>or</b>(T) <i>-&#62;</i> T</code> | El valor, o este otro si no hay. `[].first().or(0)` da `0`. El otro valor siempre se calcula, aunque no haga falta. |
| <code id="fn-option-expect">Option&#60;T&#62;.<b>expect</b>(Str) <i>-&#62;</i> T</code> | El valor, o error R008 con este mensaje si no hay. Decí qué se esperaba: `rows.first().expect("the file has no rows")`. |
| <code id="fn-option-ok_or">Option&#60;T&#62;.<b>ok_or</b>(E) <i>-&#62;</i> Result&#60;T, E&#62;</code> | Un Result: `Ok` con el valor, o `Err` con este motivo si no hay. `Some(1).ok_or("no")` da `Ok(1)`. |
| <code id="fn-option-map">Option&#60;T&#62;.<b>map</b>(fn(T) <i>-&#62;</i> U) <i>-&#62;</i> Option&#60;U&#62;</code> | Cambia el valor si hay uno, y deja None como está. `Some(2).map(\|n\| n * 2)` da `Some(4)`. |
| <code id="fn-option-and_then">Option&#60;T&#62;.<b>and_then</b>(fn(T) <i>-&#62;</i> Option&#60;U&#62;) <i>-&#62;</i> Option&#60;U&#62;</code> | Como `map`, con una función que da a su vez un Option, para que no quede un Option dentro de otro. `Some("v1").and_then(\|t\| t.strip_prefix("v"))` da `Some("1")`. |

## Result

| Forma | Qué hace |
|---|---|
| <code id="fn-result-is_ok">Result&#60;T, E&#62;.<b>is_ok</b>() <i>-&#62;</i> Bool</code> | Dice si es `Ok`. |
| <code id="fn-result-is_err">Result&#60;T, E&#62;.<b>is_err</b>() <i>-&#62;</i> Bool</code> | Dice si es `Err`. `(try { "x".int() }).is_err()` da `true`. |
| <code id="fn-result-or">Result&#60;T, E&#62;.<b>or</b>(T) <i>-&#62;</i> T</code> | El valor de `Ok`, o este otro si es `Err`. `(try { "x".int() }).or(0)` da `0`. |
| <code id="fn-result-ok">Result&#60;T, E&#62;.<b>ok</b>() <i>-&#62;</i> Option&#60;T&#62;</code> | El valor de `Ok` como Option, y None si es `Err`. Para quedarte con lo que funcionó: `xs.filter_map(\|t\| (try { t.int() }).ok())`. |
| <code id="fn-result-err">Result&#60;T, E&#62;.<b>err</b>() <i>-&#62;</i> Option&#60;E&#62;</code> | El motivo de `Err` como Option, y None si es `Ok`. Después de `try` es el mensaje: `(try { fail("no") }).err()` da `Some("no")`. |
| <code id="fn-result-map">Result&#60;T, E&#62;.<b>map</b>(fn(T) <i>-&#62;</i> U) <i>-&#62;</i> Result&#60;U, E&#62;</code> | Cambia el valor de `Ok`, y deja `Err` como está. `(try { "4".int() }).map(\|n\| n * 2)` da `Ok(8)`. |

## Un valor para todos: Shared<T>

| Forma | Qué hace |
|---|---|
| <code id="fn-shared-get">Shared&#60;T&#62;.<b>get</b>() <i>-&#62;</i> T</code> | Lo que hay adentro ahora. Es una copia como cualquier otro valor, así que un cambio posterior del `Shared` no la cambia. |
| <code id="fn-shared-set">Shared&#60;T&#62;.<b>set</b>(T)</code> | Pone otro valor en lugar del anterior. Error R010 dentro de una función que `update` o `change` llama para el mismo `Shared`. |
| <code id="fn-shared-update">Shared&#60;T&#62;.<b>update</b>(fn(T) <i>-&#62;</i> T) <i>-&#62;</i> T</code> | Llama a la función con el valor que hay, guarda lo que da y lo devuelve: `let n = hits.update(\|n\| n + 1);`. Si la función falla, no cambia nada. La función no puede cambiar el mismo `Shared` de otra manera, que es el error R010. Para una lista o un mapa que crece, `push`, `put` y `update_at` no lo copian entero. |
| <code id="fn-shared-change">Shared&#60;T&#62;.<b>change</b>(fn(T) <i>-&#62;</i> (T, U)) <i>-&#62;</i> U</code> | Como `update` para una función que da dos valores: el primero se guarda, y el segundo vuelve. Así se puede mirar y sacar en un solo paso: `queue.change(\|all\| (all.skip(1), all.first()))`. |
| <code id="fn-shared-push">Shared&#60;[T]&#62;.<b>push</b>(T)</code> | Agrega un valor al final de la lista que hay adentro. |
| <code id="fn-shared-put">Shared&#60;&#123;K: V&#125;&#62;.<b>put</b>(K, V)</code> | Pone un valor bajo una clave del mapa que hay adentro, en lugar del que estaba. |
| <code id="fn-shared-find">Shared&#60;&#123;K: V&#125;&#62;.<b>find</b>(K) <i>-&#62;</i> Option&#60;V&#62;</code> | Lo que hay bajo esta clave del mapa que hay adentro, o None. |
| <code id="fn-shared-remove">Shared&#60;&#123;K: V&#125;&#62;.<b>remove</b>(K) <i>-&#62;</i> Option&#60;V&#62;</code> | Saca una clave del mapa que hay adentro, y da lo que había bajo ella, o None. |
| <code id="fn-shared-update_at">Shared&#60;&#123;K: V&#125;&#62;.<b>update_at</b>(K, V, fn(V) <i>-&#62;</i> V) <i>-&#62;</i> V</code> | `update` para una sola clave del mapa que hay adentro. Si no hay nada bajo ella, la función recibe el valor que se le da: `hits.update_at("/", 0, \|n\| n + 1)`. |

## Conexiones WebSocket

| Forma | Qué hace |
|---|---|
| <code id="fn-ws-recv">WebSocket.<b>recv</b>() <i>-&#62;</i> Option&#60;Str&#62;</code> | Espera el próximo texto del otro lado, y da None cuando la conexión se cerró. Los pings se responden solos. Error R004 si el mensaje no es texto. |
| <code id="fn-ws-send">WebSocket.<b>send</b>(Str)</code> | Manda un texto. Error R013 si la conexión termina mientras se manda. |
| <code id="fn-ws-join">WebSocket.<b>join</b>(Str)</code> | Agrega esta conexión WebSocket a una sala de difusión con nombre. Volver a llamarlo para la misma sala no tiene efecto. Error R010 cuando el WebSocket está cerrado. |
| <code id="fn-ws-leave">WebSocket.<b>leave</b>(Str)</code> | Quita esta conexión WebSocket de una sala de difusión con nombre. Salir de una sala a la que no pertenece no tiene efecto. Error R010 cuando el WebSocket está cerrado. |
| <code id="fn-ws-broadcast">WebSocket.<b>broadcast</b>(Str, Str)</code> | Envía un mensaje de texto a cada WebSocket abierto que esté unido a la sala indicada. Las conexiones en las que falla el envío se cierran y se quitan de todas las salas sin detener la entrega a las demás. Error R010 cuando el WebSocket emisor está cerrado. |
| <code id="fn-ws-close">WebSocket.<b>close</b>()</code> | Termina la conexión en orden, con el código 1000. Cerrarla otra vez no hace nada. |

## Conexiones: Tcp

| Forma | Toca | Qué hace |
|---|---|---|
| <code id="fn-tcp-read">Tcp.<b>read</b>(Int) <i>-&#62;</i> Bytes</code> | `read` | Espera hasta que llegue algo y da como máximo esta cantidad de bytes. Vacío significa que el otro lado terminó. Las partes no tienen que ver con cómo se envió: leé hasta tener lo que necesitás. |
| <code id="fn-tcp-read_line">Tcp.<b>read_line</b>() <i>-&#62;</i> Option&#60;Str&#62;</code> | `read` | La próxima línea sin su final, o None cuando no vienen más. Error R013 si una línea tiene más de 1 MB, y después sigue la próxima. Para un tiempo propio, preguntá antes con `wait_line`. |
| <code id="fn-tcp-write">Tcp.<b>write</b>(T)</code> | `read` | Envía todo un texto o Bytes, y espera si el otro lado es lento. No agrega un fin de línea. |
| <code id="fn-tcp-wait">Tcp.<b>wait</b>(Float) <i>-&#62;</i> Bool</code> | `read` | Espera como máximo estos segundos, y dice si `read` tiene algo que hacer: llegó algo, o el otro lado terminó. No es un error que se acabe el tiempo. |
| <code id="fn-tcp-wait_line">Tcp.<b>wait_line</b>(Float) <i>-&#62;</i> Bool</code> | `read` | Espera como máximo estos segundos una línea entera, y dice si `read_line` puede seguir sin esperar. El otro lado puede enviar una línea en muchas partes chicas, y este es el tiempo para todas. |

## Esperar conexiones: Listener

| Forma | Toca | Qué hace |
|---|---|---|
| <code id="fn-listener-accept">Listener.<b>accept</b>() <i>-&#62;</i> Tcp</code> | `read` | Espera la próxima conexión. Para un tiempo propio, preguntá antes con `wait`. Con 1000 cosas abiertas espera un segundo a que haya lugar, y después es el error R013, que `try` atrapa. |
| <code id="fn-listener-wait">Listener.<b>wait</b>(Float) <i>-&#62;</i> Bool</code> | `read` | Espera como máximo estos segundos, y dice si hay una conexión para aceptar. |
| <code id="fn-listener-port">Listener.<b>port</b>() <i>-&#62;</i> Int</code> | `read` | Su puerto, también cuando lo eligió el sistema. |

## Paquetes: Udp

| Forma | Toca | Qué hace |
|---|---|---|
| <code id="fn-udp-send_to">Udp.<b>send_to</b>(Str, T)</code> | `net` | Envía un texto o Bytes como un paquete de hasta 65507 bytes: `u.send_to("example.com:53", data)`. Se puede perder, y nadie avisa. |
| <code id="fn-udp-receive">Udp.<b>receive</b>() <i>-&#62;</i> (Str, Bytes)</code> | `read` | Espera un paquete y da la dirección de quien lo envió y lo que trae: `let (from, data) = u.receive();`. |
| <code id="fn-udp-reply">Udp.<b>reply</b>(Str, T)</code> | `read` | Envía un paquete de vuelta a una dirección que dio `receive` del mismo Udp. |
| <code id="fn-udp-wait">Udp.<b>wait</b>(Float) <i>-&#62;</i> Bool</code> | `read` | Espera como máximo estos segundos, y dice si hay un paquete. |
| <code id="fn-udp-port">Udp.<b>port</b>() <i>-&#62;</i> Int</code> | `read` | Su puerto. Uno de `udp()` tiene puerto después de su primer paquete. |

## Todo lo que queda abierto: Tcp, Listener, Udp, Window, GlWindow, Image, Playing

| Forma | Toca | Qué hace |
|---|---|---|
| <code id="fn-open-close">T.<b>close</b>()</code> | `read` | Lo cierra, para todas las copias del valor. Cerrarlo otra vez no hace nada, y usarlo después es error R010, también para quien lo esté esperando en otro hilo. Lo que sigue abierto se cierra cuando termina el programa, también si termina con un error. |

## Ventanas: Window, GlWindow, Image

| Forma | Toca | Qué hace |
|---|---|---|
| <code id="fn-window"><b>window</b>(Str, Int, Int) <i>-&#62;</i> Window</code> | `window` | Abre una ventana con un lienzo de este tamaño en píxeles: `window("Stones", 320, 240)`. La ventana muestra el lienzo lo más grande que puede. Necesita la opción `--allow-window`, y en un test no tiene pantalla. Error R012 si no hay pantalla. |
| <code id="fn-gamepad"><b>gamepad</b>(Int) <i>-&#62;</i> Option&#60;Gamepad&#62;</code> | `window` | El gamepad 0 a 3, consultado una vez por cuadro: sus palancas `left` y `right` de -1.0 a 1.0, a la derecha y para abajo, sus gatillos `triggers` de 0.0 a 1.0, y los nombres de los botones que están apretados (`held`) y de los que se apretaron ahora (`pressed`), como `"a"`, `"start"` y `"left_bumper"`. `"a"` es el de abajo de los cuatro, diga lo que diga. None cuando no hay gamepad. |
| <code id="fn-image"><b>image</b>(Int, Int, Bytes) <i>-&#62;</i> Image</code> | `read` | Una imagen a partir de Bytes: 4 por píxel (rojo, verde, azul, alfa), fila por fila desde arriba. Error R004 si la cantidad de bytes no corresponde. |
| <code id="fn-picture"><b>picture</b>(Bytes) <i>-&#62;</i> Image</code> | `read` | Una imagen de un archivo PNG: `picture(read_bytes("hero.png"))`. Error R004 si el archivo está dañado o no es un PNG, y R009 si es demasiado grande. |
| <code id="fn-window-show">Window.<b>show</b>() <i>-&#62;</i> Float</code> | `read` | Muestra lo dibujado, espera el próximo de 60 cuadros por segundo y recibe lo que hizo el usuario. Da los segundos desde el cuadro anterior, para mover las cosas igual de rápido en cualquier computadora: `x += 100.0 * dt`. |
| <code id="fn-window-is_open">Window.<b>is_open</b>() <i>-&#62;</i> Bool</code> | `read` | Hasta que la cierra el usuario o el programa: `while w.is_open() { ... }`. Es el único método que no es un error después de `w.close()`. |
| <code id="fn-window-held">Window.<b>held</b>(Str) <i>-&#62;</i> Bool</code> | `read` | Dice si una tecla está apretada ahora. Los nombres son los de un teclado inglés: `"left"`, `"a"`, `"space"`, `"enter"`, `"escape"`, `"shift"`. |
| <code id="fn-window-pressed">Window.<b>pressed</b>(Str) <i>-&#62;</i> Bool</code> | `read` | Dice si una tecla se apretó desde el cuadro anterior, una sola vez por cada vez. |
| <code id="fn-window-typed">Window.<b>typed</b>() <i>-&#62;</i> Str</code> | `read` | El texto que se escribió desde el cuadro anterior, en el idioma del teclado. Enter y backspace son teclas y no texto. |
| <code id="fn-window-mouse">Window.<b>mouse</b>() <i>-&#62;</i> (Float, Float)</code> | `read` | Dónde está el mouse, en píxeles del lienzo: `let (x, y) = w.mouse();`. Puede estar afuera. |
| <code id="fn-window-wheel">Window.<b>wheel</b>() <i>-&#62;</i> Float</code> | `read` | Cuánto giró la rueda desde el cuadro anterior. Hacia arriba es positivo. |
| <code id="fn-window-clicked">Window.<b>clicked</b>(Str) <i>-&#62;</i> Bool</code> | `read` | Dice si un botón del mouse se apretó desde el cuadro anterior: `"left"`, `"middle"` o `"right"`. |
| <code id="fn-window-dragging">Window.<b>dragging</b>(Str) <i>-&#62;</i> Bool</code> | `read` | Dice si un botón del mouse está apretado ahora. |
| <code id="fn-window-clear">Window.<b>clear</b>(Str)</code> | `read` | Llena todo el lienzo. Los colores son `"#ff8800"`, `"#ff880080"` con alfa, o un nombre como `"red"`. |
| <code id="fn-window-rect">Window.<b>rect</b>(Float, Float, Float, Float, Str)</code> | `read` | Un rectángulo lleno: `w.rect(x, y, width, height, color)`, con x e y en su esquina superior izquierda. |
| <code id="fn-window-round_rect">Window.<b>round_rect</b>(Float, Float, Float, Float, Float, Str)</code> | `read` | Un rectángulo lleno con esquinas redondas: `w.round_rect(x, y, width, height, radius, color)`. El radio es como máximo la mitad del lado más corto. |
| <code id="fn-window-circle">Window.<b>circle</b>(Float, Float, Float, Str)</code> | `read` | Un círculo lleno: `w.circle(x, y, radius, color)`, con x e y en el centro. |
| <code id="fn-window-line">Window.<b>line</b>(Float, Float, Float, Float, Float, Str)</code> | `read` | Una línea de este ancho: `w.line(x1, y1, x2, y2, width, color)`. |
| <code id="fn-window-polygon">Window.<b>polygon</b>([(Float, Float)], Str)</code> | `read` | Una forma llena con estas esquinas, 4096 como máximo: `w.polygon([(0.0, 0.0), (9.0, 0.0), (0.0, 9.0)], "red")`. |
| <code id="fn-window-text">Window.<b>text</b>(Float, Float, Float, Str, Str)</code> | `read` | Escribe un texto: `w.text(x, y, size, text, color)`, con x e y en su esquina superior izquierda. `size` es el alto de una línea en píxeles. |
| <code id="fn-window-text_width">Window.<b>text_width</b>(Float, Str) <i>-&#62;</i> Float</code> | `read` | Cuánto va a medir de ancho un texto: `w.text_width(size, text)`. En el medio del lienzo empieza en `(width - w.text_width(size, text)) / 2.0`. De varias líneas cuenta la más ancha. |
| <code id="fn-window-image">Window.<b>image</b>(Image, Float, Float)</code> | `read` | Dibuja una imagen que hizo `picture` o `image`, con su esquina superior izquierda acá. |
| <code id="fn-window-sprite">Window.<b>sprite</b>(Image, (Float, Float, Float, Float), (Float, Float, Float, Float), Bool, Float)</code> | `read` | Dibuja una parte de una imagen en cualquier tamaño: `w.sprite(sheet, (16, 0, 16, 16), (x, y, 48, 48), false)`. Las dos son x, y, ancho y alto, primero en píxeles de la imagen y después en los del lienzo. El cuarto la espeja de izquierda a derecha. Un quinto, que se puede omitir, la gira alrededor del centro de su lugar: un ángulo en radianes, en el sentido de las agujas del reloj. Los píxeles quedan nítidos. |
| <code id="fn-window-camera">Window.<b>camera</b>(Float, Float, Float)</code> | `read` | Ve desde otro lugar lo que se dibuja después: `w.camera(x, y, zoom)` pone el punto x, y en la esquina de arriba a la izquierda y agranda todo `zoom` veces. `w.camera(0.0, 0.0, 1.0)` la termina. Mueve formas, imágenes y texto, y no `clear` ni `mouse`. Error R001 si el zoom no es mayor que 0 o un número no es finito. |
| <code id="fn-image-size">Image.<b>size</b>() <i>-&#62;</i> (Int, Int)</code> | `read` | El ancho y el alto de una imagen, en píxeles. |
| <code id="fn-window-view">Window.<b>view</b>() <i>-&#62;</i> (Float, Float, Float)</code> | `read` | Dónde está el lienzo en la ventana: izquierda, arriba y escala, en píxeles de la ventana. Es para una biblioteca que dibuja en la ventana; cambia con el tamaño de la ventana. |
| <code id="fn-window-handle">Window.<b>handle</b>() <i>-&#62;</i> Ptr</code> | `lib` | El número de la ventana en el sistema, para una biblioteca que dibuja en ella: el HWND en Windows. En un test es `Ptr::NULL`. |
| <code id="fn-gl_open"><b>gl_open</b>(Str, Int, Int) <i>-&#62;</i> GlWindow</code> | `window` | Abre una ventana 3D OpenGL con buffer de profundidad (`GlWindow`) bajo `needs window` y `--allow-window`. Carga `opengl32.dll` dinámicamente en Windows; devuelve R012 en plataformas sin soporte OpenGL todavía. |
| <code id="fn-gl_is_open"><b>gl_is_open</b>(GlWindow) <i>-&#62;</i> Bool</code> | `read` | Verdadero hasta que la persona o el programa cierren la ventana 3D. |
| <code id="fn-gl_clear"><b>gl_clear</b>(GlWindow, Float, Float, Float)</code> | `read` | Fija el color de fondo RGB del cuadro 3D (0.0 a 1.0) y limpia los triángulos en cola. Error R001 fuera de 0..=1. |
| <code id="fn-gl_camera"><b>gl_camera</b>(GlWindow, Float, Float, Float, Float, Float, Float, Float)</code> | `read` | Fija la posición de cámara `(px, py, pz)`, el destino `(tx, ty, tz)` y el campo de visión vertical en grados (0 < fov < 180). |
| <code id="fn-gl_cube"><b>gl_cube</b>(GlWindow, Float, Float, Float, Float, Float, Float, Float, Float, Float, Float)</code> | `read` | Encola un cubo sombreado rotado y escalado (12 triángulos) en `(x, y, z)` con rotación en radianes `(rx, ry, rz)`, `size` positivo y color RGB (0.0 a 1.0). |
| <code id="fn-gl_triangles"><b>gl_triangles</b>(GlWindow, [(Float, Float, Float)], [(Float, Float, Float)])</code> | `read` | Encola triángulos con color desde listas iguales de vértices y colores RGB `(Float, Float, Float)` (múltiplo de 3 vértices, hasta 100.000 triángulos por cuadro). |
| <code id="fn-gl_mesh"><b>gl_mesh</b>([(Float, Float, Float)], [(Float, Float, Float)]) <i>-&#62;</i> Mesh</code> | `read` | Una forma 3D hecha de triángulos, que se arma una sola vez: una lista de vértices y otra de colores (rojo, verde y azul de 0.0 a 1.0), tres por triángulo. No necesita ventana y tiene como máximo 100.000 triángulos. Error R001 si las listas no corresponden. |
| <code id="fn-gl_textured_mesh"><b>gl_textured_mesh</b>([(Float, Float, Float)], [(Float, Float)], Image) <i>-&#62;</i> Mesh</code> | `read` | Una forma 3D con una imagen encima: `gl_textured_mesh(points, uvs, image)`. `uvs` tiene para cada punto un lugar de la imagen, con `(0.0, 0.0)` abajo a la izquierda y `(1.0, 1.0)` arriba a la derecha; más allá la imagen se repite. Los lados de la imagen son potencias de dos de 1 a 1024, como 64 o 256. Se dibuja con `gl_draw`; la luz y la niebla funcionan como con `gl_mesh`. La transparencia no se usa. Error R001 si las listas no corresponden o la imagen tiene otros lados. |
| <code id="fn-gl_draw"><b>gl_draw</b>(GlWindow, Mesh, Float, Float, Float, Float, Float, Float, Float)</code> | `read` | Pone una malla en el cuadro: `gl_draw(w, mesh, x, y, z, rx, ry, rz, size)`. Los giros van en radianes. La misma malla se puede dibujar muchas veces. |
| <code id="fn-gl_light"><b>gl_light</b>(GlWindow, Float, Float, Float, Float)</code> | `read` | Dónde está el sol, y la parte de cada color que se ve sin él, de 0.0 a 1.0. Es para las mallas y queda hasta que se cambie. |
| <code id="fn-gl_fog"><b>gl_fog</b>(GlWindow, Float, Float)</code> | `read` | Desde la primera distancia hasta la segunda, las mallas van tomando el color de `gl_clear`. Llamá a `gl_clear` y a `gl_camera` antes que a `gl_draw`. |
| <code id="fn-gl_text"><b>gl_text</b>(GlWindow, Float, Float, Float, Str, Str)</code> | `read` | Escribe delante de la escena 3D: `gl_text(w, x, y, size, text, color)`, en píxeles del tamaño con que se abrió la ventana. El color es un texto, como en `w.text`, sin transparencia. |
| <code id="fn-gl_show"><b>gl_show</b>(GlWindow) <i>-&#62;</i> Float</code> | `read` | Dibuja e intercambia el cuadro 3D y devuelve los segundos desde el anterior. Error R010 tras cerrar o 600 cuadros después del cierre del usuario. |
| <code id="fn-gl_key_held"><b>gl_key_held</b>(GlWindow, Str) <i>-&#62;</i> Bool</code> | `read` | Verdadero mientras la tecla indicada (mismos nombres que en ventanas 2D) esté presionada en la ventana 3D. |
| <code id="fn-gl_key_pressed"><b>gl_key_pressed</b>(GlWindow, Str) <i>-&#62;</i> Bool</code> | `read` | Si una tecla bajó desde el último cuadro, aunque ya esté arriba. Sirve para saltos y menús; `gl_key_held` es para caminar. |
| <code id="fn-gl_mouse"><b>gl_mouse</b>(GlWindow) <i>-&#62;</i> (Float, Float)</code> | `read` | Dónde está el mouse en una ventana 3D, en los lugares de `gl_text`. Puede estar afuera. |
| <code id="fn-gl_look"><b>gl_look</b>(GlWindow, Bool) <i>-&#62;</i> (Float, Float)</code> | `read` | Para mirar alrededor con el mouse, en cada cuadro: `true` lo retiene en la ventana, sin que se vea, y da cuánto se movió desde el último, a la derecha y para abajo. `false` lo suelta. Cuando otra ventana tiene el teclado, el mouse queda libre solo. |
| <code id="fn-gl_clicked"><b>gl_clicked</b>(GlWindow, Str) <i>-&#62;</i> Bool</code> | `read` | Si un botón del mouse bajó desde el último cuadro: `"left"`, `"right"`, `"middle"`. |
| <code id="fn-gl_dragging"><b>gl_dragging</b>(GlWindow, Str) <i>-&#62;</i> Bool</code> | `read` | Verdadero mientras un botón del mouse está apretado en una ventana 3D. |
| <code id="fn-gl_close"><b>gl_close</b>(GlWindow)</code> | `read` | Cierra la ventana 3D y libera su contexto OpenGL. |

## Sonido: Sound, Playing

| Forma | Toca | Qué hace |
|---|---|---|
| <code id="fn-sound"><b>sound</b>(Bytes) <i>-&#62;</i> Sound</code> | `read` | Un sonido a partir de los Bytes de un archivo WAV: `sound(read_bytes("shot.wav"))`. De 8, 16, 24 o 32 bits o float, con uno o dos canales. Error R004 con cualquier otra cosa, como un MP3. |
| <code id="fn-tone"><b>tone</b>(Str, Float, Float) <i>-&#62;</i> Sound</code> | `read` | Un sonido sin archivo: `tone("square", 660.0, 0.15)` con una onda, su altura en Hz y sus segundos, 60 como máximo. `"sine"` es suave, `"square"` áspera y `"noise"` es ruido, sin altura. Se va apagando hasta el final. |
| <code id="fn-sound-play">Sound.<b>play</b>(Float) <i>-&#62;</i> Playing</code> | `sound` | Inicia el sonido y no espera. El volumen 1.0 es el de la grabación, y 10.0 el máximo. Necesita la opción `--allow-sound`. Que no haya dispositivo no es un error, y en un test no se oye nada. |
| <code id="fn-sound-play_loop">Sound.<b>play_loop</b>(Float) <i>-&#62;</i> Playing</code> | `sound` | Lo mismo, una y otra vez hasta `p.stop()`: para la música. |
| <code id="fn-playing-volume">Playing.<b>volume</b>(Float)</code> | `read` | Cambia el volumen mientras suena. |
| <code id="fn-playing-side">Playing.<b>side</b>(Float)</code> | `read` | De qué lado se oye: -1.0 es la izquierda y 1.0 la derecha. |
| <code id="fn-playing-stop">Playing.<b>stop</b>()</code> | `read` | Lo termina. Después del final, este y los demás métodos no hacen nada. |
| <code id="fn-playing-is_playing">Playing.<b>is_playing</b>() <i>-&#62;</i> Bool</code> | `read` | Dice si todavía suena. |
| <code id="fn-playing-finish">Playing.<b>finish</b>()</code> | `read` | Espera hasta el final: `tone("sine", 880.0, 0.3).play(0.5).finish();`. Error R010 con uno que se repite. |

## Registros que devuelven

Son registros comunes, con nombre.

| Registro | Campos |
|---|---|
| <span id="record-file">`File`</span> | `path: Str, name: Str, ext: Str, size: Int, modified: Int, dir: Bool` |
| <span id="record-hit">`Hit`</span> | `path: Str, line: Int, text: Str` |
| <span id="record-out">`Out`</span> | `code: Int, out: Str, err: Str` |
| <span id="record-resp">`Resp`</span> | `status: Int, body: Str, headers: {Str: Str}` |
| <span id="record-gamepad">`Gamepad`</span> | `left: (Float, Float), right: (Float, Float), triggers: (Float, Float), held: [Str], pressed: [Str]` |
| <span id="record-httprequest">`HttpRequest`</span> | `method: Str, path: Str, body: Str, query: {Str: Str}, headers: {Str: Str}, params: {Str: Str}` |
| <span id="record-httpresponse">`HttpResponse`</span> | `status: Int, body: Str, headers: {Str: Str}` |
| <span id="record-httperror">`HttpError`</span> | `status: Int, code: Str, message: Str` |
| <span id="record-htmlnode">`HtmlNode`</span> | `node: Json` |
| <span id="record-obj">`Obj`</span> | `points: [(Float, Float, Float)], materials: [Str], uvs: [(Float, Float)]` |
| <span id="record-form">`Form`</span> | `values: {Str: Str}, errors: {Str: Str}` |
| <span id="record-upload">`Upload`</span> | `name: Str, type: Str, data: Bytes` |

## Nombres de otros lenguajes

Estos nombres se aceptan y significan la función que está al lado.

| Se acepta | Significa |
|---|---|
| `length` | `len` |
| `size` | `len` |
| `count` | `len` |
| `to_uppercase` | `upper` |
| `to_lowercase` | `lower` |
| `toUpperCase` | `upper` |
| `toLowerCase` | `lower` |
| `startsWith` | `starts_with` |
| `startswith` | `starts_with` |
| `endsWith` | `ends_with` |
| `endswith` | `ends_with` |
| `strip` | `trim` |
| `includes` | `contains` |
| `contains_key` | `has` |
| `unwrap_or` | `or` |
| `reverse` | `rev` |
| `reversed` | `rev` |
| `sorted` | `sort` |
| `dedup` | `unique` |
| `forEach` | `each` |
| `for_each` | `each` |
| `reduce` | `fold` |
| `flatMap` | `flat_map` |
| `indexOf` | `index_of` |
| `append` | `push` |
| `entries` | `pairs` |
| `items` | `pairs` |
| `split_whitespace` | `words` |
| `sort_by_key` | `sort_by` |
| `sleep` | `wait` |
| `bitand` | `bit_and` |
| `bitor` | `bit_or` |
| `bitxor` | `bit_xor` |

Estos métodos de otros lenguajes se aceptan y no hacen nada, porque los valores se copian cuando hace falta: `iter`, `into_iter`, `iter_mut`, `collect`, `clone`, `cloned`, `copied`, `to_vec`, `to_owned`, `as_str`, `to_string_lossy`.
