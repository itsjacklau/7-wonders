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

// How to do it by hand, and the program for each kind of computer.
const chromeWay = "In Chrome, open the menu <b>⋮</b>, then <b>Cast, save and share → Install page as app</b>.";
const devices = {
  windows: {
    name: "Windows",
    steps: ["In Edge, open the menu <b>…</b>, then <b>More tools → Apps → Install this site as an app</b>.", chromeWay],
    files: [["7-wonders-windows.zip", "Download for Windows"]],
    start: "Select <b>Extract All</b> and open <b>Play on this PC</b>. If Windows says it protected your PC, select <b>More info</b>, then <b>Run anyway</b>.",
  },
  mac: {
    name: "Mac",
    steps: ["In Safari, open <b>File → Add to Dock</b>.", chromeWay],
    files: [["7-wonders-mac.tar.gz", "Download for Mac"]],
    start: "Double-click the file to unpack it. Open <b>Play on this Mac</b>. If macOS stops it, go to <b>System Settings → Privacy & Security</b> and select <b>Open Anyway</b>.",
  },
  iphone: { name: "iPhone and iPad", steps: ["In Safari, tap <b>Share</b>, then <b>Add to Home Screen</b>.", "Open 7 Wonders from your Home Screen and log in once."] },
  android: { name: "Android", steps: ["In Chrome, open the menu <b>⋮</b>.", "Tap <b>Add to Home screen</b>, then <b>Install</b>."] },
  linux: {
    name: "Linux",
    steps: [chromeWay],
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

function showApp() {
  const { steps, files, start } = devices[device], here = device === thisDevice(), list = files ? "ul" : "ol"; // one way for each browser, or one after another
  // A browser installs only from HTTPS or this computer. An iPhone adds any site.
  const able = isSecureContext || device === "iphone";
  const how =
    asApp ? "<p>You are using the app now.</p>"
    : installOffer && here ? ""
    : able ? `<${list}>${map(steps, (step) => `<li>${step}</li>`)}</${list}>`
    : "<p>Browsers install an app only from an address with HTTPS.</p>";
  main.innerHTML =
    heading("app", "The same account and games, with an icon and a window of its own", asApp ? "" : choices("device", Object.fromEntries(Object.entries(devices).map(([k, { name }]) => [k, name])), device, "Your device")) +
    `<section class="get-app">
 <div class="get-app-box"><img src="/app-icon.png" alt="" width="64" height="64"><div><h2>7 Wonders</h2><p>It updates itself.</p>${how}</div>${!asApp && installOffer && here ? btn("Install", "installApp", "primary") : ""}</div>
 ${files ? `<div class="get-app-box">${icon("app")}<div><h2>Your own copy</h2><p>This program runs the whole game on your computer, also without the internet. It has accounts and games of its own, and people on your Wi-Fi can join.</p><p>${start}</p></div><div class="actions">${map(files, ([file, label]) => `<a class="button" href="${kitAddress}/releases/latest/download/${file}">${label}</a>`)}</div></div>` : ""}
 </section>`;
}
