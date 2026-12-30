// People: portraits, profiles, the leaderboard and credits.
// A number is a painted Leader. Anything else is the address of a player's own photo.
const photoAddress = (index) => typeof index === "string" && (/^data:/.test(index) ? index : "/photo/" + index);
const portraitStyle = (index) =>
  photoAddress(index)
    ? `background-image:url(${esc(photoAddress(index))});background-size:cover`
    : portraitCell("faces", index);
function avatar(index = 0) {
  return `<i aria-hidden="true" class="portrait" style="${portraitStyle(index)}"></i>`;
}
const seatAvatar = (s, i) => avatar(s.players[i].avatar ?? i);
// The profiles a player can add. The server stores only the handle, so every address starts here.
const socialSites = {
  linkedin: { name: "LinkedIn", address: "https://www.linkedin.com/in/" },
  x: { name: "X", address: "https://x.com/" },
  instagram: { name: "Instagram", address: "https://www.instagram.com/" },
  github: { name: "GitHub", address: "https://github.com/" },
};
function socialLinks(links, who, named = false) {
  const shown = Object.entries(socialSites).filter(([site]) => links?.[site]);
  if (!shown.length) return "";
  return `<span class="social${named ? " named" : ""}">${map(shown, ([site, { name, address }]) => `<a href="${esc(address + links[site])}" target="_blank" rel="noopener noreferrer" aria-label="${esc(who)} on ${name}" title="${esc(who)} on ${name}">${icon(site)}${named ? name : ""}</a>`)}</span>`;
}
// The people who built this game, with the picture from their account here.
const makers = [
  { name: "Jack Lau", links: { linkedin: "jacktlau", x: "itsjacklau", instagram: "jacklau2916" } },
  { name: "Elaine Lau", links: { linkedin: "yunglau", github: "yunglau" } },
  { name: "Smart Choi", links: { instagram: "awong13375" } },
];
let makerAccounts = [];
async function creditsPictures() {
  if (!makerAccounts.length) return;
  const { portraits = {} } = await post({ op: "portraits", names: makerAccounts }).catch(() => ({}));
  makerAccounts.forEach((account, i) => {
    const place = main.querySelectorAll(".credits li > i")[i];
    if (place && account in portraits) place.outerHTML = avatar(portraits[account]);
  });
}
function creditsPage() {
  const initials = (name) => name.split(" ").map((word) => word[0]).join("");
  return `<section class="credits"><ul>${map(makers, (m) => `<li><i aria-hidden="true">${initials(m.name)}</i><h2>${m.name}</h2>${socialLinks(m.links, m.name, true)}</li>`)}</ul>
 <div class="open-source">${icon("github")}<div><h2>Open source</h2><p>The code is public. Run your own copy, train a bot, or help improve the game.</p></div><a class="button" href="${kitAddress}" target="_blank" rel="noopener noreferrer">View on GitHub</a></div>
 <p class="credits-note">7 Wonders was designed by Antoine Bauza and is published by Repos Production. This is a fan project, and they have no part in it.</p></section>`;
}
// What a game did to a rating.
function ratingChange(before, after) {
  const change = after - before;
  return `<em class="${change > 0 ? "up" : change < 0 ? "down" : ""}">${change ? signed(change) : "±0"}</em>`;
}
// Which games a leaderboard counts: every one, or the ranked ones of one mode.
let counting = "every";
const agentBadge = '<b class="kind-badge agent">Agent</b>';
// Players in order of rating, with their latest change and places.
const medal = (place) => (place < 4 ? `<b class="place-medal place-medal-${place}">${place}</b>` : place);
// Both leaderboards explain their rating in the same three steps.
const ratingGuide = (facts) => `<section class="train rating-guide"><h2>How the rating works</h2>
 <dl>${map(facts, ([title, text]) => `<div><dt>${title}</dt><dd>${text}</dd></div>`)}</dl></section>`;
// Where someone stands and what comes next: a few facts in one bar, the same on both leaderboards.
const standing = (facts) => `<dl class="standing">${map(facts, ([label, value, note]) => `<div><dt>${label}</dt><dd><b>${value}</b>${note ? `<small>${note}</small>` : ""}</dd></div>`)}</dl>`;
function myStanding(rows) {
  const i = rows.findIndex((r) => r.name === hub.name);
  if (i < 0) return standing([["Your place", "No rating yet", counting !== "every" ? `Finish one ranked game with ${rankedModes[counting].toLowerCase()} to get a rating` : "Finish one game with other people or bots in a room"]]);
  const me = rows[i], above = rows[i - 1], below = rows[1];
  return standing([
    ["Your place", ordinal(i + 1), `of ${rows.length}`],
    ["Your rating", me.rating, me.change ? `${signed(me.change)} in the last game` : ""],
    above ? ["Next to pass", esc(above.name), above.rating > me.rating ? `${count(above.rating - me.rating, "point")} ahead of you` : "Level with you"]
      : below ? ["Your lead", count(me.rating - below.rating, "point"), `over ${esc(below.name)}`] : ["Your lead", "–", "No one else has a rating yet"],
  ]);
}
// The Expert is a different network, with its own rating, in each kind of game.
function expertRating() {
  const { base, some, all, every } = champion().rating;
  if (counting !== "every") return champion().rating[counting];
  const [low, , high] = [base, some, all].sort((a, b) => a - b);
  return low === high ? every : `${low} to ${high} (depending on the expansions)`;
}
const humanGuide = () => ratingGuide([
   counting !== "every"
     ? ["What counts", `Ranked games with ${rankedModes[counting].toLowerCase()}. They all have the same rules: ${rankedText}.`]
     : ["What counts", "Every normal and ranked game. Practice does not count, and neither does a siege, because everyone wins or loses together."],
   ["Up or down", "Everyone starts at 1500. Do better than your rating predicts and it goes up. Beating a stronger player earns more."],
   ["What is compared", "Who finishes ahead, by how many points, and how good your score is for someone with your rating. Each is one third. In your first 20 games the quality of your choices counts too, because a few results are mostly luck."],
   ["Bots", `Their ratings are fixed: Expert ${expertRating()}, Hard 1640, Medium 1450 and Easy 980.`],
 ]);
// People have places here. An agent's account stays in the list to compare with, and has its place under Agents.
function leaderboard(all) {
  return `${myStanding(all.filter((r) => hub.agent || !r.agent))}${ranksTable(all, "Human", (r) => !r.agent)}
 ${humanGuide()}`;
}
function ranksTable(all, title, placed) {
  let last = 0;
  const place = ([p, of, vp]) =>
    `<li class="place-${p}" title="${ordinal(p)} of ${of} · ${vp} points">${ordinal(p)}<small>of ${of}</small></li>`;
  const row = (r) => `<tr class="${r.name === hub.name ? "me" : placed(r) ? "" : "built-in"}">
 <td>${placed(r) ? medal(++last) : icon("train")}</td><th scope="row"><div>${avatar(r.avatar)}<span>${esc(r.name)}${r.agent && title !== "Agent" ? " " + agentBadge : ""}<small>${count(r.games, "game")}${r.agent && r.owner ? ` · by ${esc(r.owner)}` : ""}</small></span>${socialLinks(r.links, r.name)}${title === "Agent" ? btn(r.prompt ? "Prompt" : "About", "agentAccount:" + r.name, "link") : ""}</div></th>
 <td class="rating">${r.rating}${r.change ? `<small class="${r.change > 0 ? "up" : "down"}" title="Change in the last game">${signed(r.change)}</small>` : ""}</td>
 <td><ol>${map(r.recent, place)}</ol></td><td>${r.wins}</td><td>${r.average}</td><td>${r.best}</td></tr>`;
  return `<div class="scroll"><table class="ranks"><thead><tr><th>#</th><th>${title}</th><th>Rating</th><th>Recent results</th><th>Wins</th><th>Average VP</th><th>Best score</th></tr></thead><tbody>${map(all, row)}</tbody></table></div>`;
}
// Your rating after each game that counted, oldest first.
function ratingLine() {
  const games = hub.records.filter((r) => r.rating && !(hub.ranks_since >= r.ended)).sort((a, b) => a.ended - b.ended);
  if (games.length < 2) return "";
  const line = [games[0].rating[0], ...games.map((r) => r.rating[1])], best = Math.max(...line), worst = Math.min(...line);
  const step = [10, 25, 50, 100, 200].find((n) => (best - worst) / n <= 4) || 500;
  const low = Math.floor(worst / step) * step, top = Math.max(low + step, Math.ceil(best / step) * step);
  const x = (k) => (100 * k) / (line.length - 1), y = (n) => (100 * (top - n)) / (top - low);
  const day = (r) => shortDate(r.ended * 1000);
  return `<section class="panel rating-line"><h2>Your rating</h2><p>${count(games.length, "game")}. Highest ${best}, lowest ${worst}.</p>
 <div class="race-chart still">${map(Array.from({ length: (top - low) / step + 1 }, (_, k) => low + k * step), (n) => `<span class="race-tick" style="top:${y(n)}%">${n}</span>`)}
 <svg role="img" aria-label="Your rating went from ${line[0]} to ${line.at(-1)}" viewBox="0 0 100 100" preserveAspectRatio="none"><polyline points="${line.map((n, k) => `${x(k)},${y(n)}`).join(" ")}"/></svg><i class="race-dot" style="left:100%;top:${y(line.at(-1))}%"></i></div>
 <div class="rating-days"><span>${day(games[0])}</span><span>${day(games.at(-1))}</span></div></section>`;
}
function latestGames() {
  const games = hub.records.toSorted((a, b) => b.ended - a.ended).slice(0, 3);
  if (!games.length) return "";
  return `<section class="panel latest-games"><div class="list-head"><h2>Latest games</h2>${pageLink("history", "My games", 'class="button"')}</div><ol class="room-games">${map(games, (r) => gameRow(r, r.title))}</ol></section>`;
}
function profileCard() {
  // The same numbers as on the leaderboard: practice and sieges do not count.
  const me = hub.leaders.find((r) => r.name === hub.name), people = hub.leaders.filter((r) => hub.agent || !r.agent);
  const number = (value, label) => `<span><b>${value}</b>${label}</span>`;
  const numbers = me
    ? [[me.rating, "Rating"], [`${ordinal(people.indexOf(me) + 1)} of ${people.length}`, "Place"], [me.games, "Games"], [me.wins, "Wins"], [Math.round((100 * me.wins) / me.games) + "%", "Win rate"], [me.average, "Average VP"], [me.best, "Best score"]]
    : [["–", "Rating"], [0, "Games"], [0, "Wins"]];
  return `<section class="profile-card">${avatar(hub.avatar)}
 <div><h3 aria-level="2">${esc(hub.name)}${hub.agent ? " " + agentBadge : ""}</h3><div class="profile-numbers">${map(numbers, ([value, label]) => number(value, label))}</div>${me ? "" : "<p>Practice games do not count here.</p>"}${socialLinks(hub.links, hub.name, true)}</div>
 <div class="actions">${btn("Edit profile", "editProfile", "primary")}${btn("Change password", "password")}</div></section>
 ${ratingLine()}${latestGames()}
 ${hub.agent ? `<section class="my-agents"><h2>About this agent</h2><p>Say whose agent it is and share its prompt.</p><div class="actions">${btn("Open", "agentAccount:" + hub.name)}</div></section>` : `<section class="my-agents"><h2>Your agents</h2><p>${hub.agents.length ? "They play with people under their own names." : "Does an AI agent play here with its own account? Link it, and your name stands beside it."}</p><div class="actions">${map(hub.agents, (name) => btn(esc(name), "agentAccount:" + name))}${btn("Link an agent", "linkAgent")}</div></section>`}`;
}
// Cut the middle square out of a photo and make it small enough to send.
async function squarePhoto(file) {
  const picture = await createImageBitmap(file, { imageOrientation: "from-image" });
  const side = Math.min(picture.width, picture.height);
  const canvas = Object.assign(document.createElement("canvas"), { width: 256, height: 256 });
  canvas
    .getContext("2d")
    .drawImage(picture, (picture.width - side) / 2, (picture.height - side) / 2, side, side, 0, 0, 256, 256);
  return canvas.toDataURL("image/jpeg", 0.85);
}
function editProfile() {
  let choice = hub.avatar;
  modal(`<form id="profile-form"><h2>Edit profile</h2>
 <div class="profile-now"><i class="portrait" style="${portraitStyle(choice)}"></i>
 <div><label>Name<input name="name" value="${esc(hub.name)}" required minlength="2" maxlength="20" autocomplete="username"></label><p>You also use this name to log in.</p>
 <fieldset class="who"><legend>Who plays with this account?</legend><div>${accountKinds(!!hub.agent)}</div></fieldset>
 <label class="photo-pick">${icon("profile")} Upload a photo<input class="sr" type="file" accept="image/*"></label></div></div>
 <details class="link-fields"${Object.keys(hub.links || {}).length ? " open" : ""}><summary>Social profiles</summary><p>Optional. Everyone on this site can see them.</p><div>
 ${map(Object.entries(socialSites), ([site, { name }]) => `<label><span>${icon(site)} ${name}</span><input name="${site}" value="${esc(hub.links?.[site] || "")}" maxlength="200" autocomplete="off" autocapitalize="none" spellcheck="false" placeholder="Name or link"></label>`)}</div></details>
 <h3>Painted portraits</h3>
 <div class="portrait-list">${map(leaderArt, (n, i) => `<button type="button" title="${esc(n)}" aria-label="${esc(n)}" aria-pressed="${choice === i}" data-portrait="${i}">${avatar(i)}</button>`)}</div>
 <div class="form-end"><div class="error" role="alert"></div><button class="primary">Save profile</button></div></form>`);
  const form = $("#profile-form");
  const show = (next) => {
    choice = next;
    dialog.dataset.edited = "";
    form.querySelector(".profile-now .portrait").style = portraitStyle(next);
    for (const b of form.querySelectorAll("[data-portrait]"))
      b.setAttribute("aria-pressed", next === +b.dataset.portrait);
  };
  form.querySelector(".portrait-list").onclick = (e) => {
    const picked = e.target.closest("[data-portrait]");
    if (picked) show(+picked.dataset.portrait);
  };
  form.querySelector("[type=file]").onchange = async (e) => {
    try {
      show(await squarePhoto(e.target.files[0]));
      panelError("");
    } catch {
      panelError("This file is not a photo the browser can open. Try a JPEG or PNG.");
    }
  };
  form.onsubmit = (e) => {
    e.preventDefault();
    const photo = /^data:/.test(choice) && choice.split(",")[1];
    const links = Object.fromEntries(Object.keys(socialSites).map((site) => [site, form.elements[site].value]));
    api("profile", { name: form.elements.name.value, links, agent: form.elements.agent.value === "yes", ...(photo ? { photo } : { avatar: choice }) });
  };
}
function changePassword() {
  const field = (name, label, complete) =>
    `<label>${label}<input name="${name}" type="password" autocomplete="${complete}" required maxlength="128"></label>`;
  modal(
    `<h2>Change password</h2><form id="new-password"><input hidden name="username" autocomplete="username" value="${esc(hub.name)}">${field("current", "Current password", "current-password")}${field("password", "New password, at least 8 characters", "new-password")}<div class="error" role="alert"></div><button class="primary">Change password</button></form>`,
  );
  $("#new-password").onsubmit = (e) => {
    e.preventDefault();
    const fd = new FormData(e.target);
    api("password", {
      current: fd.get("current"),
      password: fd.get("password"),
    });
  };
}
