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
  "Maker module": "Módulo Maker", "Its sockets, wired to:": "Tiene conectado:",
  "Sent to {x}°": "Enviado a {x}°", "Effort": "Esfuerzo", "Pin": "Pin",
  "Drag it to feel its strength.": "Tira de él para notar su fuerza.",
  "Loose: drag it wherever you like.": "Está suelto: llévalo adonde quieras.",
  "Fixed to the table.": "Fijo a la mesa.", "Drag it: it gives as far as its servos let it.": "Tira de ella: cede lo que sus servos le dejan.",
  "Weight": "Peso", "Light trail": "Estela de luz", "What the physics sees": "Lo que ve la física", "Wires": "Cables",
  "real time": "tiempo real", "frames/s": "imágenes/s", "emulated": "emulado",
  "Servo": "Servo", "sent": "enviado", "is at": "está a", "force": "fuerza", "Show": "Mostrar", "Console": "Consola",
  "Testing it…": "Probándolo…", "It works": "Funciona", "Something fails": "Algo falla",
  "Press {x}": "Pulsar {x}", "top": "el botón de arriba", "bottom": "el botón de abajo", "left": "izquierda", "right": "derecha", "up": "arriba", "down": "abajo",
  "Touch the screen": "Tocar la pantalla", "Wait {x} s": "Esperar {x} s", "Check {x}": "Comprobar {x}", "Check what the app says": "Comprobar lo que dice la app",
  "Take a picture": "Hacer una foto", "Use {x}": "Usar {x}", "Move {x} by hand": "Mover {x} con la mano", "Tilt the Kode Dot": "Inclinar el Kode Dot",
  "Hold a card to it": "Acercarle una tarjeta", "Point a remote at it": "Apuntarle con un mando",
  "Type to the Kode Dot": "Escríbele al Kode Dot", "Close": "Cerrar", "Drop a .bin to run it": "Suelta un .bin para usarlo",
};
const es = (navigator.language || "").toLowerCase().startsWith("es");
document.documentElement.lang = es ? "es" : "en";

/** @text in the window's language, its {x} filled with @x. */
export const t = (text, x) => ((es && ES[text]) || text).replace("{x}", x);
export const has = (text) => text in ES;   // for the tests
/** A number as this language writes it. */
export const num = (v, digits = 0) => v.toLocaleString(es ? "es" : "en", { minimumFractionDigits: digits, maximumFractionDigits: digits });
