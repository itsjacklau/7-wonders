# Design playbook

How every screen looks, and why. Change the look in one place, `web/css/theme.css`, and use its names everywhere else.

## The rules

1. **Light and quiet.** The page has the color of light stone and panels are white with a thin border. Color belongs to the cards, the pieces and the one thing to do next.
2. **One main button.** A screen has at most one filled button. Every other button is white with a border.
3. **One height.** Buttons, menus and text fields are `--control` (36px) tall. Under a finger they are 40px or more.
4. **Three weights.** `--regular` for text, `--medium` for names and controls, `--strong` for headings and totals. Nothing is bolder. The title of a page has its own font, `--title`, which has one weight.
5. **Same kind, same size.** Buttons, tiles and cards in a row are equally wide and tall, and their icons are equally large. The longest name sets the width. A window keeps its size when you go from one of its tabs to the next, and what they have in common, such as the board, stays in the same place (see `modal` in `core.js`). Buttons for players come from `seatPicker` in `table.js`.
6. **Few words.** Show a symbol the player knows, and put its name in the tooltip and in the text for screen readers. Leave a box out when it has nothing to say.
7. **The Wonder is in the middle.** Resources, yellow, red, green and blue cards stand above it. Black cards and Leaders are on its left and guilds on its right, with the same space on both sides.
8. **A price looks like a price.** Put *Costs* before what someone pays and keep it apart from what they get. A symbol alone does not say which of the two it is.
9. **What lights up works everywhere.** When a box changes under the pointer, a click on any part of it does the same thing.
10. **One name for one thing.** The button, the rules and the report use the same word, and it is the publisher's where there is one: *discard*, not *sell*.
11. **No decoration in the controls.** No thick colored edge on one side of a box, and numbers in circles only for steps that are done in that order. The theme has [its own places](#the-theme).

## The theme

The cards and boards bring the ancient world. Around them it shows in a few places, and never on a button, a menu or a field:

| What | Where |
| --- | --- |
| Marcellus, after Roman inscriptions (`--title`) | Titles of pages, the name of the game, and the Ages |
| A seal (`--age`, `--age-light`) | The icon beside the title of a page, in bronze, and the number of an Age |
| The seven Wonders on the horizon (`--skyline`) | The bottom of every page except a game in progress |
| The border of the printed cards (`--meander`) | Signing in |
| A laurel (`--gold`) | Who won |

All of it is drawn in CSS and SVG, so the open-source copy has it too.

The pictures that leave the site, `web/js/picture.js` for a finished game and `web/preview.jpg` for a link, show the same gold, font and border on one of our own paintings of a Wonder at night. They carry the logo and the name, because people see them without the site around them.

Each Age has the color on the back of its cards and its own time of day, so that a glance at the table tells which one it is:

| Age | Color | Sky at the top of the page |
| --- | --- | --- |
| I | Bronze | Dawn |
| II | Blue | Noon |
| III | Purple | Dusk |

`data-age` gives an element these colors. The page has it during a game, and so do the turns in the log, the end of an Age and the Ages of a replay. The number is always there too, for people who do not see the difference between the colors.

## Text sizes

| Name | Size | For |
| --- | --- | --- |
| `--text-xs` | 12px | Labels |
| `--text-sm` | 13px | Secondary text |
| `--text-md` | 14px | Text and controls |
| `--text-lg`, `--text-xl` | 15, 16px | Important text, section titles |
| `--text-2xl`, `--text-3xl` | 18, 22px | Window titles |
| `--text-4xl` | 26px | Page titles |

Sizes are in `rem`. They stay the same on every laptop and grow only on larger screens.

## Colors

| Name | For |
| --- | --- |
| `--page`, `--surface`, `--surface-3` | The page, panels, and quiet fills |
| `--text`, `--text-2`, `--label` | Text, secondary text, labels |
| `--accent`, `--accent-soft` | The main button, and what is selected |
| `--good`, `--good-soft` | A gain |
| `--bad`, `--bad-soft` | A loss, a price you cannot pay, or a button that deletes |
| `--go`, `--bad-deep` | Filled green and red, with `--on-deep` words |

Text needs a contrast of at least 4.5 to 1. Cards, boards and tokens keep the colors they are printed in.

## Space and corners

Leave 8px between controls, 12px between cards and 20px between sections. Corners are `--r-m` on controls, `--r-l` on panels and `--r-xl` on windows. Use `--lift-1` for panels and `--lift-3` for windows.

On a phone, leave 16px at the sides of a page and inside a panel. A part of a panel gets a line above it there, not a box of its own.

## On a phone

The pages are in a tab bar at the bottom, with five tabs of the same width. Another page goes under **More**. A game has no tab bar, so its **Menu** button has everything. Windows, the game log and the chat open from the bottom edge. The handle at the top shows that you can pull them down to close them, and `swipes` in `core.js` does it. A swipe to the side goes to the next card. A small button or link has room around it for a finger. Keep both the notch and the home bar free with `--safe-top` and `--safe-bottom`. All of it is in `web/css/phone.css`.

## Before you add something

- Does the player need it to decide something now? If not, put it in How to play or leave it out.
- Is there already a class for it? Start with `.actions`, `.tile`, `.roomline`, `.filters`, `.chip` and `.settings`.
- Look at it at 1280×720, 1440×900, 1920×1080 and on a phone 390px wide.
