// Get the app: the site as an app with its own window, and the programs for a computer without the site.
const asApp = matchMedia("(display-mode: standalone)").matches || navigator.standalone === true;
// Chrome and Edge offer to install the site. Keep the offer for the button on this page.
let installOffer = null;
addEventListener("beforeinstallprompt", (e) => {
  e.preventDefault();
  installOffer = e;
  if (page === "app") showApp();
});
addEventListener("appinstalled", () => {
  installOffer = null;
  notify("Installed. Open 7 Wonders from your apps.");
  if (page === "app") showApp();
});
async function installApp() {
  const offer = installOffer;
  installOffer = null; // it works once
  await offer.prompt();
  if (page === "app") showApp();
}

// How to do it by hand, and the program for each kind of computer. A computer has one way for each browser, a phone has steps.
const chromeWay = ["Chrome", "<b>⋮</b> → <b>Cast, save and share</b> → <b>Install page as app</b>"];
const devices = {
  windows: {
    name: "Windows",
    ways: [["Edge", "<b>…</b> → <b>More tools</b> → <b>Apps</b> → <b>Install this site as an app</b>"], chromeWay],
    files: [["7-wonders-setup.exe", "Download for Windows"]],
    start: "If Windows says it protected your PC, select <b>More info</b>, then <b>Run anyway</b>.",
  },
  mac: {
    name: "Mac",
    ways: [["Safari", "<b>File</b> → <b>Add to Dock</b>"], chromeWay],
    files: [["7-wonders-mac.dmg", "Download for Mac"]],
    start: "Drag 7 Wonders to Applications. If macOS does not open it, go to <b>System Settings</b> → <b>Privacy & Security</b> and select <b>Open Anyway</b>.",
  },
  iphone: { name: "iPhone", steps: ["In Safari on your iPhone or iPad, tap <b>Share</b>, then <b>Add to Home Screen</b>.", "Open 7 Wonders from your Home Screen and log in once."] },
  android: { name: "Android", steps: ["In Chrome, open the menu <b>⋮</b>.", "Tap <b>Add to Home screen</b>, then <b>Install</b>."] },
  linux: {
    name: "Linux",
    ways: [chromeWay],
    files: [["7-wonders-linux-x86_64.tar.gz", "Download for Linux"], ["7-wonders-linux-arm64.tar.gz", "For ARM"]],
    start: "Unpack it and run <code>./seven-wonders --open</code> in its folder.",
  },
};
const thisDevice = () => {
  const about = navigator.userAgent;
  // An iPad says that it is a Mac.
  if (/iPhone|iPad/.test(about) || (/Mac/.test(about) && navigator.maxTouchPoints > 1)) return "iphone";
  return /Android/.test(about) ? "android" : /Windows/.test(about) ? "windows" : /Mac/.test(about) ? "mac" : "linux";
};
let device = thisDevice();

const appFacts = (facts) => `<dl class="get-app-facts">${map(facts, ([name, fact]) => `<div><dt>${name}</dt><dd>${fact}</dd></div>`)}</dl>`;

function showApp() {
  const { ways, steps, files, start } = devices[device], here = device === thisDevice();
  // A browser installs only from HTTPS or this computer. An iPhone adds any site.
  const able = isSecureContext || device === "iphone";
  const how =
    asApp ? "<p>You are using it now.</p>"
    : installOffer && here ? btn("Install", "installApp", "primary")
    : !able ? "<p>Browsers install an app only from an address with HTTPS.</p>"
    : ways ? `<h3>Install it from your browser’s menu</h3>${appFacts(ways)}`
    : `<h3>How to install it</h3><ol>${map(steps, (step) => `<li>${step}</li>`)}</ol>`;
  main.innerHTML =
    heading("app", "7 Wonders with its own icon and window", asApp ? "" : choices("device", Object.fromEntries(Object.entries(devices).map(([k, { name }]) => [k, name])), device, "Your device")) +
    `<div class="get-app">
 <section><header><img src="/app-icon-full.png" alt="" width="48" height="48"><h2>Play online</h2>${files ? '<span class="kind-badge ranked">Recommended</span>' : ""}</header>
 ${appFacts([["Account", "The one you have now"], ["Play with", "Anyone on this site, and bots"], ["Updates", "Automatic"]])}<div class="get-app-how">${how}</div></section>
 ${files ? `<section><header><i>${icon("app")}</i><h2>Play offline</h2></header>
 ${appFacts([["Account", "A new one, only on this computer"], ["Play with", "People on your Wi-Fi, and bots"], ["Updates", "Download the new version"]])}<div class="get-app-how"><div class="actions">${map(files, ([file, label]) => `<a class="button" href="${kitAddress}/releases/latest/download/${file}">${label}</a>`)}</div><p>${start}</p></div></section>` : ""}
 </div>`;
}
