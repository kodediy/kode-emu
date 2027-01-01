# Where things go in the window

The bar at the bottom has the places one can be in, and nothing else, so that it
does not grow with each thing that Kode Emu learns to do. What is new goes where
it belongs:

| It is… | It goes… |
|---|---|
| a place: the table, the board (while the project has one), the code, the library, the printer (while the project has something to print) | in the bar (`#dock`), five at most |
| of the project: open, recent ones, Finder, resetting its app's data | under its name, at the top left (`ui/project.js`) |
| something connected: a Kode Dot, the account | at the top right (`#corner`) |
| of one piece: the Kode Dot's battery, what a tag says | in that piece's card (`ui/cards.js`) |
| something that is put in front of the Kode Dot: a tag, a card, a remote | in the library, as an object (`ui/things.js`), and from there on the table (`ui/objects.js`). The Kode Dot's own card has only what is the Kode Dot's |
| of the table alone: the app's view, the camera, start again, Advanced | in the column at its side (`#tools`) |
| of the board alone: how it is seen, and the two or three things that each way has to choose | in the column at its side (`ui/board.js`) |
| of the printer alone: what the parts are for, which go, on which printer, printing them | in its own panel (`ui/print.js`) |
| of the code alone: compile | in the bar over the file (`ui/account.js`) |
| something done once: sound, language, connecting an AI, where to compile and where the views are, the folder of the person's own parts | in the settings of the account's menu (`ui/settings.js`) |

What needs more room than a menu, and is looked at and left, is a window over all
of it (`ui/sheet.js`): the person's projects, their plan, where to compile.

An app's view (`ui/view.js`) is a small window that floats over the table, as it
is used while the Kode Dot is looked at. Its button is there only when the
project has a view, and it opens by itself where there is room for both.

Until an AI has been connected for the first time, a button at the top right of the
table says that it can be done. In the code `#corner` is moved into the bar over the file.
