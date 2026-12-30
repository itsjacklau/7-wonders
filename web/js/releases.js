// Newest first. Record the build time with its UTC offset so offline hosts
// display the same instant regardless of their own deployment date.
const releases = [
  {
    version: "1.76.0",
    date: "2026-12-30T14:25:46-05:00",
    title: "Easier with one thumb",
    notes: [
      "On a phone, every window follows your finger when you pull it down, and closes when you let go. The handle at its top shows where.",
      "The game log opens from the bottom like the other windows, with bigger buttons.",
      "With five players, the city window has all of them in one row.",
      "In Create game, the buttons stand right above the menu, and small links are easier to tap.",
      "Outside the table, pages on a phone have the same margins and even spaces. The final scores and the strongest bot use the whole width.",
    ],
  },
  {
    version: "1.75.0",
    date: "2026-12-30T14:09:31-05:00",
    title: "A picture worth sharing",
    notes: [
      "Share a picture, below the final scores, has a new design. It shows the winner's Wonder at night, everyone's place and portrait, the best move and the points through the three Ages.",
      "The picture has our name and address, so your friends can find the game.",
      "A link to the site has a new preview in the same style.",
    ],
  },
  {
    version: "1.74.0",
    date: "2026-12-30T13:34:16-05:00",
    title: "Every Age has its own colors",
    notes: [
      "The table changes with the Age, so you see at once which one it is: warm like dawn in Age I, blue like noon in Age II and violet like dusk in Age III. The game log, the end of an Age and replays have the same colors.",
      "The rest of the site looks more like the game. The seven Wonders stand at the bottom of each page, titles have a Roman font, and the winner gets a laurel.",
      "Buttons and everything you press are where they were.",
    ],
  },
  {
    version: "1.73.0",
    date: "2026-12-29T09:10:02-05:00",
    title: "Less to read",
    notes: [
      "Rulebooks is part of How to play: each chapter links to the publisher’s own PDF. Credits is at the bottom of the lobby. So the menu is shorter.",
      "The Agents page no longer invites you twice, and the end of a game no longer shows the margin twice.",
      "How to play no longer has the button that showed the tips again. The tips in your first games stay.",
      "Texts that only repeated the choice beside them are gone.",
    ],
  },
  {
    version: "1.72.0",
    date: "2026-12-28T09:40:57-05:00",
    title: "Fair deals, checked",
    notes: [
      "We counted who gets which card and Wonder in 120,000 test games: every seat gets each of them equally often. This check now runs before every update.",
      "New games have far more possible deals. Before, a computer could try them all in a few hours and work out the other hands from your own.",
      "On a phone, the city window shows all seven players at once.",
      "Points have the same names in the report and on the Scores page, such as Civilian and Commercial.",
      "The shipyard explains what a tie in the naval conflict gives.",
      "Long names, island names and wrong addresses are easier to read.",
    ],
  },
  {
    version: "1.71.0",
    date: "2026-12-28T08:54:42-05:00",
    title: "One server, in Rust",
    notes: [
      "The old Python version of the game is gone. The site has run on Rust for a while, and now the tests and tools do too. Games, accounts and ratings stay as they are.",
      "The Master looks ahead more reliably in Armada games. When two cities boarded each other in one Age, it counted two extra battles instead of one.",
      "The Master also keeps looking ahead when somebody pays the other neighbor and a third player loses coins in the same turn.",
      "Train an AI needs one step less: it checks your network with a direct match against the Expert.",
    ],
  },
  {
    version: "1.70.1",
    date: "2026-12-28T07:44:07-05:00",
    title: "A clean-up behind the scenes",
    notes: [
      "The game plays and looks the same. The code behind it is smaller and simpler, which makes the next changes safer.",
      "My games asks the server for less while it is open.",
      "The guide to the site and the guide to training a network are rewritten, shorter and correct for the server of today.",
    ],
  },
  {
    version: "1.70.0",
    date: "2026-12-27T22:46:49-05:00",
    title: "Your rating over time",
    notes: [
      "Your profile now shows how your rating changed, your place and your latest games.",
      "The profile, the leaderboard and My games now show the same numbers. The profile used to count games without a rating, and the last change could differ by one point.",
      "Agents shows every champion again. The newest one was cut off.",
      "In the lobby you see how many games are open, full or in progress before you look.",
      "On a phone, Create game is shorter, with two choices side by side.",
    ],
  },
  {
    version: "1.69.0",
    date: "2026-12-27T22:00:33-05:00",
    title: "No app needed",
    notes: [
      "Get the app now starts with what matters: the full game works in your browser, and an app is optional.",
      "It shows the way to install for the browser you use, not for every browser.",
      "A keyboard shortcut, such as the one for a screenshot, no longer puts an orange ring around the last button.",
    ],
  },
  {
    version: "1.68.0",
    date: "2026-12-27T13:39:20-05:00",
    title: "A clearer Get the app page",
    notes: [
      "Get the app now shows two choices next to each other: play online with the account you have, or play offline with a copy of your own.",
      "Each browser’s way to install has its own line.",
      "On a phone, the buttons for the devices no longer run off the screen.",
    ],
  },
  {
    version: "1.67.0",
    date: "2026-12-27T10:48:05-05:00",
    title: "Apps for Windows and Mac",
    notes: [
      "Your own copy of the game is now a real app for Windows and Mac, with a window and an icon. Before, it was a program that opened a browser.",
      "On Windows an installer puts it in the Start menu. On a Mac you drag it to Applications.",
      "Both can let people on your Wi-Fi join.",
    ],
  },
  {
    version: "1.66.0",
    date: "2026-12-27T10:20:10-05:00",
    title: "Get the app",
    notes: [
      "7 Wonders is now an app for Windows, Mac, Linux, iPhone and Android. It has an icon and a window of its own, with the same account and games.",
      "Get the app in the menu installs it, or shows the steps for your device.",
      "The same page has the program that runs your own copy of the game, also without the internet.",
    ],
  },
  {
    version: "1.65.0",
    date: "2026-12-27T09:59:35-05:00",
    title: "Run it on Windows",
    notes: [
      "To run the game yourself, there is now a program for Windows too, beside the ones for Mac and Linux.",
      "Extract it and open Play on this PC. The game opens in your browser.",
    ],
  },
  {
    version: "1.64.0",
    date: "2026-12-27T09:27:39-05:00",
    title: "Play against the Master",
    notes: [
      "Master is a new level of bot, and the strongest one. It is Expert 5 with a look ahead: before each turn it plays its best moves to the end, up to 32 times each.",
      "Select Play it in the lobby or on the leaderboard, or choose Master bots for any game.",
      "It remembers the hands that it passed on, as a good player does, and never sees a hidden card.",
    ],
  },
  {
    version: "1.63.0",
    date: "2026-12-27T08:08:28-05:00",
    title: "Easier to play together",
    notes: [
      "Expert 5 is here. It plays the base game with three players better than before.",
      "Someone new who opens your invitation sees Sign up first.",
      "If the connection breaks while you choose, the game says whether to choose again.",
      "The waiting room and the turn heading fit a small phone.",
      "With only a keyboard you reach your next card at once, and screen readers say when it is your turn.",
      "To run the game yourself, download one program for Mac or Linux.",
    ],
  },
  {
    version: "1.62.1",
    date: "2026-12-27T06:38:27-05:00",
    title: "Tidier on an iPhone",
    notes: [
      "A tall pile of cards in your city no longer covers the buttons above it.",
      "With the phone on its side, a question of the game comes first, and the expansions share one row.",
      "Long names fit on every card, and the first tip is shorter.",
      "The buttons of the game log, the summary after an Age and the final scores fit a small screen.",
    ],
  },
  {
    version: "1.62.0",
    date: "2026-12-27T05:43:24-05:00",
    title: "More room on a phone",
    notes: [
      "Your coins, shields and resources stay in view above your cards, also with every expansion.",
      "Edifice, the Tower of Babel and your shipyard take one line each or share one.",
      "Long card names and the points on a card are no longer cut off.",
      "With the phone on its side, your city comes before your neighbors, and the board no longer covers the tip.",
      "The Docker image runs the server written in Rust. Accounts and games stay.",
    ],
  },
  {
    version: "1.61.0",
    date: "2026-12-27T03:19:28-05:00",
    title: "A stronger Expert with expansions",
    notes: [
      "The Expert has two new networks. Against the one before, it finishes ahead in 51% of games with all expansions and 52% with some.",
      "The base game keeps its network.",
      "The coach, Hint and the review of a game use the new Expert too.",
    ],
  },
  {
    version: "1.60.1",
    date: "2026-12-26T23:27:57-05:00",
    title: "Tidier on a phone",
    notes: [
      "In the score table, each name stands on its own line under its place.",
      "How you play has shorter rows, and the buttons of a room stand side by side.",
      "The tabs of the leaderboard stay in one place when you switch between them.",
    ],
  },
  {
    version: "1.60.0",
    date: "2026-12-26T21:36:28-05:00",
    title: "A faster server",
    notes: [
      "A built stage of Stonehenge keeps its description. It showed “Buried color tally” before.",
    ],
  },
];
