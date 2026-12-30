// What the window says, in English or in Spanish as the computer is.

const ES = {
  "Everything": "Todo", "Kode Dot": "Kode Dot", "Scene": "Escena", "Start again": "Empezar de nuevo", "Sound": "Sonido", "Advanced": "Avanzado",
  "Turning the Kode Dot on…": "Encendiendo el Kode Dot…", "Putting the app in…": "Metiendo la app…",
  "Lost the emulator; looking for it…": "Se ha perdido el emulador; buscándolo…", "The Kode Dot is off": "El Kode Dot está apagado",
  "The app crashed": "La app se ha estrellado", "Turn on": "Encender",
  "Slower than a real one: {x}×": "Más lento que uno real: {x}×",
  "Touch its screen, press its buttons.": "Toca su pantalla y pulsa sus botones.",
  "Hold to tilt it": "Arrastra para inclinarlo", "Shake it": "Agítalo", "Restart": "Reinícialo",
  "Battery": "Batería", "USB cable": "Cable USB", "microSD in": "microSD dentro",
  "Maker module": "Módulo Maker", "Robotics module": "Módulo Robotics", "Its sockets, wired to:": "Tiene conectado:",
  "Sent to {x}°": "Enviado a {x}°", "Effort": "Esfuerzo", "Pin": "Pin",
  "Drag it to feel its strength.": "Tira de él para notar su fuerza.",
  "Loose: drag it wherever you like.": "Está suelto: llévalo adonde quieras.",
  "Fixed to the table.": "Fijo a la mesa.", "Drag it: it gives as far as its servos let it.": "Tira de ella: cede lo que sus servos le dejan.",
  "Weight": "Peso", "All of it": "Todo junto", "Light trail": "Estela de luz", "What the physics sees": "Lo que ve la física", "Wires": "Cables",
  "real time": "tiempo real", "frames/s": "imágenes/s", "emulated": "emulado",
  "Servo": "Servo", "sent": "enviado", "is at": "está a", "force": "fuerza", "Show": "Mostrar", "Console": "Consola",
  "Testing it…": "Probándolo…", "It works": "Funciona", "Something fails": "Algo falla",
  "Press {x}": "Pulsar {x}", "top": "el botón de arriba", "bottom": "el botón de abajo", "left": "izquierda", "right": "derecha", "up": "arriba", "down": "abajo",
  "Touch the screen": "Tocar la pantalla", "Wait {x} s": "Esperar {x} s", "Check {x}": "Comprobar {x}", "Check what the app says": "Comprobar lo que dice la app",
  "Take a picture": "Hacer una foto", "Use {x}": "Usar {x}", "Move {x} by hand": "Mover {x} con la mano", "Tilt the Kode Dot": "Inclinar el Kode Dot",
  "Hold a card to it": "Acercarle una tarjeta", "Point a remote at it": "Apuntarle con un mando",
  "Type to the Kode Dot": "Escríbele al Kode Dot", "Close": "Cerrar", 
  "Open…": "Abrir…", "Opening {x}…": "Abriendo {x}…", "{x} cannot be opened": "No se puede abrir {x}", "Open another": "Abrir otra cosa",
  "It is open, and there is something to know": "Está abierto, y hay algo que saber", "Got it": "Entendido",
  "Drop a Kode project's folder, or an app's .bin": "Suelta la carpeta de un proyecto de Kode, o el .bin de una app",
  "A folder is opened from Kode Emu's app, or in a terminal with kode-emu run and the folder.": "Una carpeta se abre desde la app de Kode Emu, o en un terminal con kode-emu run y la carpeta.",
  "Parts": "Piezas", "Press": "Pulsar", "Position %": "Posición, %", "Temperature °C": "Temperatura, °C", "Humidity %": "Humedad, %",
  "More CO₂": "Más CO₂", "Less CO₂": "Menos CO₂", "Push button": "pulsador", "Potentiometer": "potenciómetro", "SG90 servo": "servo SG90",
  "SHT31 temperature and humidity (I2C)": "sensor de temperatura y humedad SHT31", "SSD1306 OLED 128×64 (I2C)": "pantalla OLED SSD1306",
  "TMP123 thermometer (SPI)": "termómetro TMP123", "MH-Z19B CO₂ (UART)": "sensor de CO₂ MH-Z19B", "KY-040 rotary encoder": "mando giratorio KY-040",
  "DHT22 temperature and humidity": "sensor de temperatura y humedad DHT22", "WS2812 LED strip": "tira de luces WS2812",

  "Restart and update": "Reiniciar y actualizar", "Kode Emu {x} is here. If you do not press, it is put in place when you close the app.": "Ya está aquí Kode Emu {x}. Si no pulsas, se pone sola al cerrar la app.",

  "Connect an AI": "Conectar una IA", "An AI": "Una IA", "Connect": "Conectar", "Disconnect": "Desconectar", "Connected": "Conectada", "Here now": "Está aquí ahora",
  "Connected to another Kode Emu": "Conectada a otro Kode Emu", "Disconnected.": "Desconectada.", "Another AI": "Otra IA",
  "It opens what it makes on this table and tests it, and you see it here.": "Abre en esta mesa lo que hace y lo prueba, y tú lo ves aquí.",
  "No AI that Kode Emu knows was found on this computer.": "No se ha encontrado en este ordenador ninguna IA que Kode Emu conozca.",
  "Done. Start a new conversation in it.": "Listo. Empieza en ella una conversación nueva.",
  "Done. If it is open, quit it and open it again.": "Listo. Si la tienes abierta, sal de ella y vuelve a abrirla.",
  "Its settings as they were are in {x}": "Sus ajustes de antes están en {x}",
  "Then ask it, in its own window:": "Y pídeselo, en su propia ventana:",
  "Read Kode Emu's guide and make me something for the Kode Dot: open it in Kode Emu and test it until it works.": "Lee la guía de Kode Emu y hazme algo para el Kode Dot: ábrelo en Kode Emu y pruébalo hasta que funcione.",
  "Any that takes a local MCP server: put this in its settings.": "Vale cualquiera que admita un servidor MCP local: pon esto en sus ajustes.",
  "Copy": "Copiar", "Copied": "Copiado", "Select it and copy it": "Selecciónalo y cópialo",
  "{x} is designing the pieces…": "{x} está diseñando las piezas…",
  "{x} is opening a project…": "{x} está abriendo un proyecto…", "{x} is testing it…": "{x} lo está probando…", "{x} is looking at the table…": "{x} está mirando la mesa…",

  "Code": "Código", "Files": "Archivos", "This project has no code yet.": "Este proyecto aún no tiene código.", "The files cannot be read: {x}": "No se pueden leer los archivos: {x}",
  "It is too big to be seen here.": "Pesa demasiado para verlo aquí.", "It is not text.": "No es texto.", "It is not there any more.": "Ya no está.",
  "Library": "Librería", "Table": "Mesa", "The parts, as big as they are. Press one to pick it up.": "Las piezas, a su tamaño real. Toca una para cogerla.",
  "Trays": "Bandejas", "Motors": "Motores", "Sensors": "Sensores", "Electronics": "Electrónica", "More parts": "Más piezas",
  "Getting the parts out…": "Sacando las piezas…", "The parts could not be got out: {x}": "No se han podido sacar las piezas: {x}",
  "Put it back": "Dejarla en la mesa", "So far it can only be seen: Kode Emu does not make it work in a project yet.": "Por ahora solo se puede ver: en un proyecto, Kode Emu todavía no la hace funcionar.",
  "Size": "Tamaño", "Top strength": "Fuerza máxima", "Speed": "Velocidad", "Voltage": "Voltaje", "Current": "Corriente", "Current if it is stuck": "Corriente si se bloquea", "Current for each motor": "Corriente por motor",
  "s for 60°": "s cada 60°", "Pins": "Conexiones", "Its name in a project": "Su nombre en un proyecto", "Move it": "Muévelo", "Make it turn": "Hazlo girar",
  "Power": "Alimentación", "Signals": "Señales", "Sensors": "Sensores", "Cable": "Cable",

  // What kode-emu says of what is opened and of the AIs (open.rs, kode_project.rs, connect.rs), one a line: a test looks for each.
  "Kode Emu does not know {0}": "Kode Emu no conoce {0}",
  "Move Kode Emu to the Applications folder first, and open it from there": "Lleva antes Kode Emu a la carpeta Aplicaciones, y ábrelo desde ahí",
  "{0} cannot be written: {1}": "{0} no se puede escribir: {1}",
  "{0} is not as Kode Emu expects, and it leaves it as it is": "{0} no está como Kode Emu espera, y lo deja como está",
  "{0} is not a whole path, from / on": "{0} no es una ruta entera, desde /",
  "{0} is not there": "{0} no está",
  "{0} is not something to open: it takes a Kode project's folder, or an app's .bin": "{0} no se puede abrir: vale la carpeta de un proyecto de Kode, o el .bin de una app",
  "The app in {0} is not built yet, and Kode Emu does not build it: run idf.py build in that folder and open it again": "La app de {0} está sin compilar, y Kode Emu no compila: ejecuta idf.py build en esa carpeta y vuelve a abrirla",
  "{0} is not a Kode project: it has no hardware/parts.json": "{0} no es un proyecto de Kode: no tiene hardware/parts.json",
  "The pieces were not taken from their design: {0}": "No se han podido sacar las piezas de su diseño: {0}",
  "Its app is not compiled yet: the pieces are here, but nothing moves": "Su app aún no está compilada: están las piezas, pero nada se mueve",
  "The wires have changed since the app was compiled: something may not work": "Los cables han cambiado desde que se compiló la app: puede que algo no funcione",
  "The pieces may not be those of the last design": "Puede que las piezas no sean las del último diseño",
  "This app may be for another board: if the screen stays black, it is that": "Puede que esta app sea para otra placa: si la pantalla se queda en negro, es por eso",
  "It has several apps, and this is {0}": "Tiene varias apps, y esta es {0}",
  "{0} turns, but it moves no piece": "{0} gira, pero no mueve ninguna pieza",
  "{0} does not know where it is, so it sees nothing": "{0} no sabe dónde está, así que no ve nada",
  "{0} is only to look at: Kode Emu does not make it work yet": "{0} solo se ve: Kode Emu aún no lo hace funcionar",
  "{0} does nothing: Kode Emu does not have that part yet": "{0} no hace nada: Kode Emu aún no tiene esa pieza",
  "{0} does nothing: it is not well plugged in": "{0} no hace nada: no está bien conectado",
  "{0} does nothing: it has no power": "{0} no hace nada: no le llega corriente",
  "In the design: {0}": "En el diseño: {0}",
  "{0} and {1} may rub or get stuck here, though your design leaves room between them. Your AI has the details, and can look into it": "«{0}» y «{1}» pueden rozar o atascarse aquí, aunque en tu diseño tengan hueco entre ellas. Tu IA tiene los detalles y puede mirarlo",
  "How it moves cannot be read (hardware/physics/scene.xml): {0}": "No se entiende cómo se mueve (hardware/physics/scene.xml): {0}",
  "{0} moves nothing: hardware/physics/scene.xml has no motor called like it": "{0} no mueve nada: en hardware/physics/scene.xml no hay ningún motor que se llame así",
  "{0} sees nothing: hardware/physics/scene.xml has no site called like it": "{0} no ve nada: en hardware/physics/scene.xml no hay ningún site que se llame así",
  "{0} does not say it is a Kode Dot app: if its screen stays black, it was made for another board": "{0} no dice que sea una app del Kode Dot: si la pantalla se queda en negro, es que está hecha para otra placa",
  "{0} cannot be read: {1}": "{0} no se puede leer: {1}",
  "{0} is empty": "{0} está vacío",
  "{0} is a whole flash memory, not an app: open the app's own .bin": "{0} es una memoria entera, no una app: abre el .bin de la propia app",
  "{0} is not an app: a Kode Dot app's .bin starts in another way": "{0} no es una app: el .bin de una app del Kode Dot empieza de otra forma",
  "{0} is cut short: copy it or build it again": "{0} está incompleto: vuelve a copiarlo o a compilarlo",
  "{0} is for another chip ({1}): the Kode Dot has an ESP32-P4": "{0} es para otro chip ({1}): el Kode Dot lleva un ESP32-P4",
  "{0} is damaged: copy it or build it again": "{0} está dañado: vuelve a copiarlo o a compilarlo",
  "{0} is not an app, but another piece of the firmware, as the bootloader is": "{0} no es una app, sino otra pieza del firmware, como el arranque",
  "{0} does not fit: {1} MB, and an app has 6 MB": "{0} no cabe: ocupa {1} MB, y una app tiene 6 MB",
  "{0} has no app: nothing in firmware/": "{0} no tiene ninguna app: no hay nada en firmware/",
  "The app in firmware/{0} is not built yet, and Kode Emu does not build it: run idf.py build in that folder and open the project again": "La app de firmware/{0} está sin compilar, y Kode Emu no compila: ejecuta idf.py build en esa carpeta y vuelve a abrir el proyecto",
  "It has several apps, and this is {0}. To try another, open its .bin: {1}": "Tiene varias apps, y esta es {0}. Para probar otra, abre su .bin: {1}",
  "{0} weighs {1} MB, and kode push leaves out what is over 10: whoever gets the project will not have it": "{0} pesa {1} MB, y kode push deja fuera lo que pasa de 10: a quien reciba el proyecto no le llegará",
  "{0} is badly written: line {1}, column {2}": "{0} está mal escrito: línea {1}, columna {2}",
  "hardware/parts.json does not say its version: it is taken for {0}": "hardware/parts.json no dice su versión: se toma por la {0}",
  "This project has version {0} of the format, and this Kode Emu reads up to {1}: get the newest Kode Emu": "Este proyecto usa la versión {0} del formato, y este Kode Emu lee hasta la {1}: consigue el último Kode Emu",
  "The version in hardware/parts.json has to be a whole number, such as {0}": "La versión en hardware/parts.json tiene que ser un número entero, como {0}",
  "{0} is a {1}, which is not in Kode's library. It has: {2}": "{0} es {1}, que no está en la librería de Kode. Tiene: {2}",
  "{0} would be called {1}, or {1}- and which of them it is": "{0} debería llamarse {1}, o {1}- y cuál de ellos es",
  "{0} would be written in lowercase, with hyphens": "{0} debería ir en minúsculas y con guiones",
  "{0} has to say either part or print, and only one of them": "{0} tiene que llevar part o print, y solo uno de los dos",
  "{0} has no option called {1}": "{0} no tiene ninguna opción llamada {1}",
  "{0} cannot be {1}. It can be: {2}": "{0} no puede ser {1}. Puede ser: {2}",
  "{0}: {1} is not in the format, and does nothing": "{0}: {1} no está en el formato y no hace nada",
  "{0} is on the table; its file for the 3D printer is not made yet: hardware/{1}": "{0} está en la mesa; falta por hacer su archivo para la impresora 3D: hardware/{1}",
  "Kode Emu only shows {0} so far, a {1}: the app will not notice it": "De momento Kode Emu solo enseña {0} ({1}): la app no lo notará",
  "{0} was compiled for other wires than the circuit has now: compile it again": "{0} se compiló con otros cables que los que tiene ahora el circuito: vuelve a compilarla",
  "{0} asks to be emulated as {1}, which Kode Emu does not have. It has: {2}": "{0} pide emularse como {1}, y Kode Emu no tiene esa pieza. Tiene: {2}",
  "hardware/parts.json has no list of parts": "hardware/parts.json no tiene la lista de piezas",
  "A part in hardware/parts.json has no id": "En hardware/parts.json hay una pieza sin id",
  "Two parts in hardware/parts.json have the same id, {0}": "En hardware/parts.json hay dos piezas con el mismo id, {0}",
  "A wire goes to {0}, and there is no such part in hardware/parts.json": "Un cable va a {0}, y esa pieza no está en hardware/parts.json",
  "A wire goes to {0} on {1}, which has no such pin": "Un cable va al pin {0} de {1}, que no lo tiene",
  "{0} is wired, but Kode Emu does not have that part yet: the app will not notice it": "{0} está conectado, pero Kode Emu aún no tiene esa pieza: la app no la va a notar",
  "{0} is not plugged in: its {1} pin reaches no pin of the Kode Dot": "{0} se queda sin conectar: su pin {1} no llega a ningún pin del Kode Dot",
  "{0} has no power, so it does nothing: wire it to {1}": "A {0} no le llega corriente y no hace nada: falta su cable a {1}",
  "{0} is taken for a {1} by its name": "{0}: por su nombre, se ha tomado como {1}",
  "There are {1} of {0}, but the circuit wires one: one is plugged in": "Hay {1} de {0}, pero el circuito conecta uno: se conecta uno",
  "{0} needs an analog pin and is on {1}. The analog ones are {2}": "{0} necesita un pin analógico y está en {1}. Los analógicos son {2}",
  "{0} and {1} are both on {2}: only one can be": "{0} y {1} están los dos en {2}: solo puede ir uno",
  "There is something to know about the wires": "Hay algo que saber de los cables",
  "There is no way for {0}'s wires that does not go through a piece: they need an opening": "Los cables de {0} no tienen por dónde pasar sin atravesar una pieza: necesitan una abertura",
  "The circuit does not fit the Kode Dot: {0}": "El circuito no encaja en el Kode Dot: {0}",
};
const es = (navigator.language || "").toLowerCase().startsWith("es");
document.documentElement.lang = es ? "es" : "en";

/** What the library says in both languages, in the window's. */
export const mine = (both) => both[es ? "es" : "en"];

/** What people call a part of a project, in the window's language. */
export const called = (p) => p?.names?.[es ? "es" : "en"] ?? p?.name;
/** The id the project gives the part J3 has as @name (servo_door is servo-door). */
export const idOf = (now, name) => now.opened?.parts?.find((p) => p.j3 === name)?.id ?? name;

/** @text in the window's language, its {x} filled with @x. */
export const t = (text, x) => ((es && ES[text]) || text).replace("{x}", () => x);
/** What kode-emu says as a text and what goes in its {0}, {1}… */
export const said = ({ text, with: what }) => t(text).replace(/\{(\d)\}/g, (_, i) => t(what[i] ?? ""));
export const has = (text) => text in ES;   // for the tests
/** A number as this language writes it, with @digits after the point, or as few as @least if the rest are zeros. */
export const num = (v, digits = 0, least = digits) => v.toLocaleString(es ? "es" : "en", { minimumFractionDigits: least, maximumFractionDigits: digits });

/** @kg as a person reads it. Tenths only under 10 g: "291,9 g" is taken for hundreds of kilos. */
export function weight(kg) {
  const g = kg * 1000;
  return Math.round(g) >= 1000 ? `${num(kg, 1)} kg` : `${num(g, g < 9.95 ? 1 : 0)} g`;
}
