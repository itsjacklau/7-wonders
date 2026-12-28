// Get the app: the site needs no app. For those who want one: the site with its own window, and a program that works without the internet.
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
const edgeWay = ["Edge", "<b>…</b> → <b>More tools</b> → <b>Apps</b> → <b>Install this site as an app</b>"];
const chromeWay = ["Chrome", "<b>⋮</b> → <b>Cast, save and share</b> → <b>Install page as app</b>"];
const devices = {
  windows: {
    name: "Windows",
    ways: [edgeWay, chromeWay],
    files: [["7-wonders-setup.exe", "Download for Windows"]],
    start: "If Windows says it protected your PC, select <b>More info</b>, then <b>Run anyway</b>.",
  },
  mac: {
    name: "Mac",
    ways: [["Safari", "<b>File</b> → <b>Add to Dock</b>"], chromeWay, edgeWay],
    files: [["7-wonders-mac.dmg", "Download for Mac"]],
    start: "Drag 7 Wonders to Applications. If macOS does not open it, go to <b>System Settings</b> → <b>Privacy & Security</b> and select <b>Open Anyway</b>.",
  },
  iphone: { name: "iPhone", steps: ["In Safari on your iPhone or iPad, tap <b>Share</b>, then <b>Add to Home Screen</b>.", "Open 7 Wonders from your Home Screen and log in once."] },
  android: { name: "Android", steps: ["In Chrome, open the menu <b>⋮</b>.", "Tap <b>Add to Home screen</b>, then <b>Install</b>."] },
  linux: {
    name: "Linux",
    ways: [chromeWay, edgeWay],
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

const thisBrowser = () => navigator.userAgent.match(/Edg|Firefox/)?.[0].replace("Edg", "Edge") || navigator.userAgent.match(/Chrome|Safari/)?.[0];

function installSteps({ ways, steps }) {
  const here = device === thisDevice();
  if (installOffer && here) return btn("Install", "installApp");
  // A browser installs only from HTTPS or this computer. An iPhone adds any site.
  if (!isSecureContext && device !== "iphone") return "<p>Browsers install an app only from an address with HTTPS.</p>";
  if (steps) return `<ol>${map(steps, (step) => `<li>${step}</li>`)}</ol>`;
  const mine = here ? ways.filter(([browser]) => browser === thisBrowser()) : [];
  return `<p>In your browser’s menu:</p><dl>${map(mine.length ? mine : ways, ([browser, way]) => `<div><dt>${browser}</dt><dd>${way}</dd></div>`)}</dl>`;
}

function showApp() {
  const { files, start } = devices[device];
  const site = asApp ? "" : `<section><h3>This site as an app</h3><p>It has its own icon and window. Your account and games stay the same.</p><div class="get-app-how">${installSteps(devices[device])}</div></section>`;
  const copy = files ? `<section><h3>Offline copy</h3><p>Play against bots without the internet, or with people on your Wi-Fi. It has its own account and games, only on that computer.</p><div class="get-app-how"><div class="actions">${map(files, ([file, label]) => `<a class="button" href="${kitAddress}/releases/latest/download/${file}">${label}</a>`)}</div><p>${start}</p></div></section>` : "";
  main.innerHTML =
    heading("app", "") +
    `<div class="get-app">
 <section class="get-app-play"><img src="/app-icon-full.png" alt="" width="64" height="64"><div><h2>${asApp ? "You are using the app" : "You don’t need an app"}</h2><p>${asApp ? "There is nothing more to install." : "The full game works in your browser, on a computer or a phone."}</p></div>${btn("Play now", "nav:lobby", "primary")}</section>
 ${site || copy ? `<div class="get-app-more"><h2>Optional apps</h2>${choices("device", Object.fromEntries(Object.entries(devices).map(([k, { name }]) => [k, name])), device, "Your device")}</div>
 <div class="get-app-kinds">${site}${copy}</div>` : ""}
 </div>`;
}
