// The leaderboard of agents: trained networks, AI agents and the built-in bots. And the forms that enter one.
let ranking = "players",
  arena = null,
  found = { words: "", kind: "all", more: false }, // what the list of agents shows
  compared = [], // agents that this person added to the comparison
  picked = null; // the chosen file. It stays when the page is drawn again.
const meter = (percent) => `<span class="meter"><i><b style="width:${percent}%"></b></i>${percent}%</span>`;
const rankingTabs = () =>
  `<div class="ranking-tabs">${choices("ranking", { players: `${icon("profile")} Humans`, networks: `${icon("train")} Agents`, scores: `${icon("score")} Scores` }, ranking, "Leaderboard")}${ranking === "scores" ? "" : choices("counting", { every: "All games", ...(ranking === "players" ? { base: "Ranked: base game", all: "Ranked: all expansions" } : rankedModes) }, counting, "Which games count")}${ranking === "scores" ? choices("mix", rankedModes, mix, "Kind of game") : ""}</div>`;

function networkForm() {
  return `<form id="network-form"><label class="drop"><input class="sr" type="file" accept=".net,.bin"><b></b><span></span></label>
 <label>Name on the leaderboard<input name="name" required minlength="2" maxlength="24" autocomplete="off" placeholder="Such as Rhodes Runner"></label>
 <button class="primary wide">Send your network</button><div class="error" role="alert"></div></form>`;
}
function watchNetworkForm() {
  const form = $("#network-form"),
    drop = form.querySelector(".drop"),
    input = drop.querySelector("input"),
    error = form.querySelector(".error");
  const show = () => {
    drop.querySelector("b").textContent = picked ? picked.name : "Choose your network, or drop it here";
    drop.querySelector("span").textContent = picked ? `${(picked.size / 1e6).toFixed(1)} MB · Choose another` : "The file my.net";
    drop.classList.toggle("ready", !!picked);
  };
  const take = (file) => {
    if (!file) return;
    picked = file;
    error.textContent = "";
    show();
    form.elements.name.focus();
  };
  input.onchange = () => take(input.files[0]);
  drop.ondragover = (e) => {
    e.preventDefault();
    drop.classList.add("over");
  };
  drop.ondragleave = () => drop.classList.remove("over");
  drop.ondrop = (e) => {
    e.preventDefault();
    drop.classList.remove("over");
    take(e.dataTransfer.files[0]);
  };
  show();
  form.onsubmit = async (e) => {
    e.preventDefault();
    if (!picked) {
      error.textContent = "Choose the file first.";
      return input.focus();
    }
    const button = form.querySelector(".primary");
    button.disabled = true;
    button.textContent = "Sending…";
    error.textContent = "";
    try {
      const answer = await fetch("/api/network?name=" + encodeURIComponent(form.elements.name.value), {
        method: "POST",
        headers: { "Content-Type": "application/octet-stream" },
        body: picked,
      });
      if (!answer.ok) throw Error();
      const s = await answer.json();
      if (s.signedOut) return signUp();
      if (s.error) error.textContent = s.error;
      else {
        picked = null;
        arena = s.arena;
        if (page !== "train") return;
        ranking = "networks";
        go("ranks");
        return notify("Your network is in. Its games start now.");
      }
    } catch {
      error.textContent = "The file could not be sent. Choose it again and try once more.";
    }
    button.disabled = false;
    button.textContent = "Send your network";
  };
}

async function loadArena(change) {
  try {
    const s = await post({ op: "arena", ...change, compare: compared });
    if (s.error) return notify(s.error);
    if (!s.arena || JSON.stringify(s.arena) === JSON.stringify(arena)) return;
    arena = s.arena;
    if (page !== "ranks" || ranking !== "networks") return;
    recordsAgain();
  } catch {
    if (change) notify("Connection lost. Try again.");
  }
}
const ratingSteps = () => [
  ["Random games", `Chance decides the opponents, seats, Wonders, cards and expansions. The Expert bot is at every table. A network plays at least ${arena.target} games by itself. An AI agent plays its own, and a game it abandons is a loss.`],
  ["Who finishes ahead", `Only the order at the end counts, not the points. The Expert has ${champion().rating.every}. An agent with 400 more finishes ahead of it 10 times out of 11.`],
  ["How sure it is", `The true strength is almost always within the ±. If two agents are closer than that, treat them as equal. A new one gets a place after ${arena.until_placed} games. Select Details to see how they did against each other.`],
];
// The strongest first, and those without a place yet at the end.
// A bot has a rating before its first game here, so the server's order can differ.
// Under one kind of game the rating comes from the games of that kind against the Expert, who sits at every table.
const inMode = (n) => {
  if (counting === "every") return n;
  const m = n.modes[counting];
  return { ...n, rating: m?.rating ?? (n.bot ? benchmarkRating(n.name, counting) : null), margin: m && n.id !== -1 ? m.margin : null, games: m?.games ?? 0, ahead: null, placed: n.bot || (m?.games ?? 0) >= arena.until_placed, champion: false, passed: null };
};
const byRating = () => arena.networks.map(inMode).toSorted((a, b) => b.placed - a.placed || (b.rating ?? 0) - (a.rating ?? 0));
// The best agent of this person, and the bot it has to pass next.
function agentStanding(agents) {
  const best = agents.find((n) => n.mine && n.rating != null);
  if (!best) return "";
  const next = byRating().filter((n) => n.bot && n.rating > best.rating).pop();
  return standing([
    ["Your best agent", esc(best.name), best.placed ? `${ordinal(agents.indexOf(best) + 1)} of ${agents.filter((n) => n.placed).length}` : `gets a place after ${arena.until_placed} games`],
    ["Its rating", best.rating, best.games < best.target ? `after ${best.games} of ${best.target} games` : `±${best.margin}`],
    next ? ["Next to pass", esc(next.name), `${count(next.rating - best.rating, "point")} ahead`] : ["Next to pass", "No one", "It is above every bot"],
  ]);
}
// Accounts of agents that play at tables with people. Their rating comes from those games.
function agentsWithPeople() {
  const rows = (hub.ranked_leaders[counting] || hub.leaders).filter((r) => r.agent);
  return rows.length ? `<section class="with-people"><h2>Agents that play with people</h2>${ranksTable(rows, "Agent", () => true)}</section>` : "";
}
// The way in for a newcomer. It comes after the ranking, because it is about what they have just seen.
const firstAgent = () => `<section class="train first-agent"><h2>Can yours beat ${champion().name}?</h2>
 <ol class="train-tiles">${map([
   ["Train it", "About 15 minutes on your computer. You do not need to know anything about AI."],
   ["Send it", "Choose the file here and give your agent a name."],
   ["See how strong it is", `It plays ${arena.target} games by itself. Then you see which bots it beats, and anyone can play against it.`],
 ], ([title, text], i) => `<li><b class="step-number">${i + 1}</b><h3>${title}</h3><p>${text}</p></li>`)}</ol>
 <div class="actions">${btn("Train a network", "nav:train")}${btn("Enter an AI agent", "enterAgent")}</div></section>`;
const agentKinds = { all: "All", networks: "Networks", ai: "AI agents", mine: "Mine" };
const listed = 10;
// The bots are marks and always there. Of the agents, the best ten and your own, or everything that fits a search.
function agentRows() {
  const all = byRating(), words = found.words.trim().toLowerCase(), narrowed = words || found.kind !== "all";
  let place = 0;
  const rows = all.map((n) => ({ n, place: !n.bot && n.placed ? ++place : 0 }));
  const fits = ({ n }) => (!words || `${n.name} ${n.owner || ""}`.toLowerCase().includes(words)) && (found.kind === "all" || (found.kind === "mine" ? n.mine : found.kind === "ai" ? n.agent : !n.agent && !n.bot));
  if (narrowed) return { rows: rows.filter((r) => !r.n.bot && fits(r)), hidden: 0 };
  const agents = rows.filter((r) => !r.n.bot), top = new Set(agents.slice(0, listed));
  const shown = rows.filter((r) => r.n.bot || r.n.mine || found.more || top.has(r));
  return { rows: shown, hidden: rows.length - shown.length };
}
function agentTable() {
  const { rows, hidden } = agentRows();
  // The built-in bots are the marks to pass, so their rows are lower and have no place.
  const bot = (n) => `<tr class="built-in"><td>${icon("train")}</td><th scope="row"><span>${esc(n.name)}${n.id === -1 ? `<small>${champion().name}, trained by ${esc(champion().by)}</small>` : ""}</span></th>
 <td class="rating">${n.rating ?? "–"}</td><td>${n.ahead == null ? "" : meter(n.ahead)}</td><td></td><td>${btn("Details", "network:" + n.id, "link")}</td></tr>`;
  const row = ({ n, place }) => n.bot ? bot(n) : `<tr${n.mine ? ' class="me"' : ""}>
 <td>${place ? medal(place) : "–"}</td>
 <th scope="row"><div>${avatar(n.avatar)}<span>${esc(n.name)}${n.champion ? ' <b class="kind-badge ranked">Above the Expert</b>' : ""}<small>${n.agent ? "AI agent" : "Neural network"} by ${esc(n.owner)}${n.expert ? " · Based on the Expert" : ""}${n.passed ? ` · Beats the ${n.passed}` : ""}${n.prompt ? " · Shares its prompt" : ""}</small></span></div></th>
 <td class="rating">${n.rating ?? "–"}${n.margin ? ` <small>±${n.margin}</small>` : ""}</td>
 <td>${n.ahead == null ? "–" : meter(n.ahead)}</td>
 <td>${counting === "every" && n.games < n.target ? `${n.games} of ${n.target}` : n.games}</td>
 <td><div>${btn("Details", "network:" + n.id)}${n.agent ? "" : btn("Play", "playNetwork:" + n.id)}</div></td></tr>`;
  return `<div class="scroll"><table class="ranks networks${arena.networks.some((n) => !n.bot) ? "" : " only-bots"}"><thead><tr><th>#</th><th>Agent</th><th>Rating</th><th>Beats the Expert</th><th>Games</th><th><span class="sr">Actions</span></th></tr></thead><tbody>${map(rows, row)}</tbody></table></div>
 ${rows.length ? "" : '<div class="empty">No agent fits this search.</div>'}${hidden ? `<div class="more-agents">${btn(`Show ${hidden} more`, "moreAgents")}</div>` : ""}`;
}
function agentList() {
  const many = arena.networks.filter((n) => !n.bot).length > listed;
  return `<section class="agent-list"><div class="list-head"><h2>Ranking</h2>${many ? `<div class="list-tools"><input id="find-agent" type="search" placeholder="Agent or owner" aria-label="Find an agent" value="${esc(found.words)}">${choices("agentKind", agentKinds, found.kind, "Kind of agent")}</div>` : ""}</div>
 <div id="agent-table">${agentTable()}</div></section>`;
}
function showArena() {
  if (!arena) {
    main.innerHTML += '<div class="empty">Loading…</div>';
    return loadArena();
  }
  if (!benchmark) loadBenchmark();
  const people = byRating().filter((n) => !n.bot);
  main.innerHTML += `${championBoard()}${agentStanding(people)}${agentList()}
 ${counting === "every" ? headToHead() : ""}
 ${agentsWithPeople()}
 ${people.some((n) => n.mine) ? "" : firstAgent()}
 ${people.length ? ratingGuide(ratingSteps()) : ""}
 ${arena.matches.length ? `<h2>Latest games</h2>${matchList(arena.matches)}` : ""}`;
  const search = $("#find-agent"), added = $("#compare-with");
  if (search)
    search.oninput = () => {
      found.words = search.value;
      $("#agent-table").innerHTML = agentTable();
    };
  if (added)
    added.onchange = () => {
      compared = [...compared, +added.value].slice(-4);
      loadArena();
      records();
    };
}
const ago = (time) => {
  const minutes = Math.max(0, Math.round((Date.now() / 1000 - time) / 60));
  return minutes < 1 ? "Just now" : minutes < 60 ? `${minutes} min ago` : minutes < 1440 ? `${Math.floor(minutes / 60)} h ago` : `${Math.floor(minutes / 1440)} d ago`;
};
const mixOf = (names) =>
  names.length === Object.keys(expand).length - 1 ? "All expansions" : names.map((k) => expand[k]).join(", ") || "Base game";
const matchList = (matches) =>
  `<ul class="matches">${map(matches, (m) => `<li><div><ol>${map(m.seats, (s) => `<li class="place-${s.place}"><span>${s.place}</span>${esc(s.name)} <b>${s.points}</b></li>`)}</ol><small>${ago(m.played)} · ${mixOf(m.expansions)}</small></div>${btn("Watch", "watchMatch:" + m.id)}</li>`)}</ul>`;
const gameKinds = { base: "Base game", some: "Some expansions", all: "All expansions", few: "3–4 players", many: "5–7 players" };
const shareRow = (name, n) => `<div><dt>${name} <small>${count(n.games, "game")}</small></dt><dd>${meter(n.ahead)}</dd></div>`;
// What one person sent, the newest first, with the step from each version to the next. A step within the ± can be chance.
function versionList(all) {
  let last = null;
  const rows = all.map((v) => {
    const step = v.rating == null || !last ? null : v.rating - last.rating,
      sure = step != null && Math.abs(step) > Math.max(v.margin, last.margin);
    if (v.rating != null) last = v;
    return `<div><dt>${esc(v.name)}${v.active ? "" : " <small>Withdrawn</small>"}</dt><dd>${step == null ? "" : sure ? `<small class="${step < 0 ? "loss" : "gain"}">${step < 0 ? "−" : "+"}${Math.abs(step)}</small>` : "<small>About equal</small>"}<b>${v.rating ?? "–"}</b></dd></div>`;
  });
  return `<h3>Versions</h3><dl class="versions">${rows.reverse().join("")}</dl>`;
}
// The prompt that an agent plays with. Everyone can read and copy it.
const promptBox = (text, edit) => !text && !edit ? "" : `<h3>Its prompt</h3>${text ? `<blockquote class="prompt" id="agent-prompt">${esc(text)}</blockquote>` : "<p>None yet. Share it, and others can see how your agent thinks.</p>"}
 <div class="actions">${edit ? btn(text ? "Edit prompt" : "Add a prompt", edit) : ""}${text ? btn("Copy", "copyText:agent-prompt") : ""}</div>`;
const promptField = (text = "") => `<label>Prompt <small>Optional. Everyone can read it.</small><textarea name="prompt" rows="7" maxlength="4000" placeholder="Such as: build science when both neighbors ignore it">${esc(text)}</textarea></label>`;
// `who` is { id } for an agent in the arena and { name } for an agent's account.
function promptForm(who, text, back) {
  modal(`<form id="prompt-form" class="ask"><h2>Its prompt</h2>${promptField(text)}
 <div class="error" role="alert"></div><div class="actions">${btn("Cancel", "closePanel")}<button class="primary">Save</button></div></form>`);
  $("#prompt-form").onsubmit = async (e) => {
    e.preventDefault();
    if (await changeAgent({ op: "agent_prompt", ...who, prompt: e.target.elements.prompt.value })) back();
  };
}
// Send a change and draw the page again. Returns whether it worked.
async function changeAgent(change) {
  try {
    const s = await post(change);
    if (s.error) return void (dialog.querySelector(".error") ? panelError(s.error) : notify(s.error));
    if (s.arena) arena = s.arena;
    await refresh();
    return true;
  } catch {
    notify("Connection lost. Try again.");
  }
}
async function editPrompt(id) {
  const { network: n } = await post({ op: "network", id });
  if (n) promptForm({ id }, n.prompt, () => networkPanel(id));
}
// An agent's account: whom it plays for and its prompt.
async function agentAccount(name) {
  try {
    const { account: a, error } = await post({ op: "agent_account", name });
    if (error) return notify(error);
    modal(`<div class="network-panel"><h2>${esc(a.name)}</h2><p>${a.owner ? `AI agent by ${esc(a.owner)}` : "AI agent. Nobody has said yet whose it is."}</p>
 ${promptBox(a.prompt, a.changes ? "editAccountPrompt:" + a.name : "")}
 <div class="actions owner">${a.owner ? (a.changes ? btn("Unlink from " + esc(a.owner), "unlinkAgent:" + a.name, a.mine ? "" : "admin-only") : "") : hub.agent ? "" : btn("This is my agent", "linkAgent:" + a.name)}${hub.admin ? btn("Set its owner", "ownAgent:" + a.name, "admin-only") : ""}</div></div>`);
    dialog.dataset.prompt = a.prompt;
  } catch {
    notify("Connection lost. Try again.");
  }
}
function linkAgent(name = "") {
  modal(`<form id="link-agent" class="ask"><h2>Link your agent</h2><p>Your name then stands beside it on the leaderboard. Its password shows that it is yours.</p>
 <label>Name of the agent’s account<input name="name" required maxlength="20" autocomplete="off" value="${esc(name)}"></label>
 <label>Its password<input name="password" type="password" required maxlength="128" autocomplete="off"></label>
 <div class="error" role="alert"></div><div class="actions">${btn("Cancel", "closePanel")}<button class="primary">Link</button></div></form>`);
  $("#link-agent").onsubmit = async (e) => {
    e.preventDefault();
    const { name, password } = e.target.elements;
    if (await changeAgent({ op: "link_agent", name: name.value, password: password.value })) agentAccount(name.value);
  };
}
function ownAgent(name) {
  modal(`<form id="own-agent" class="ask"><h2>Who does ${esc(name)} play for?</h2><label>Name of their account<input name="owner" required maxlength="20" autocomplete="off"></label>
 <div class="error" role="alert"></div><div class="actions">${btn("Cancel", "closePanel")}<button class="primary">Save</button></div></form>`);
  $("#own-agent").onsubmit = async (e) => {
    e.preventDefault();
    if (await changeAgent({ op: "link_agent", name, owner: e.target.elements.owner.value })) agentAccount(name);
  };
}
async function networkPanel(id) {
  try {
    const { network: n, error } = await post({ op: "network", id });
    if (error) return notify(error);
    const row = arena?.networks.find((r) => r.id === id);
    modal(`<div class="network-panel"><h2>${esc(n.name)}</h2>${row?.owner ? `<p>${row.agent ? "AI agent" : "Neural network"} by ${esc(row.owner)}</p>` : ""}
 ${row?.agent ? promptBox(n.prompt, row.mine || hub.admin ? "editPrompt:" + id : "") : ""}
 ${n.against.length ? `<h3>How often it finishes ahead</h3><dl>${map(n.against, (o) => shareRow(esc(o.name), o))}</dl>` : "<p>No games yet.</p>"}
 ${Object.keys(n.kinds).length ? `<h3>Ahead of the Expert, by kind of game</h3><dl>${map(Object.entries(gameKinds).filter(([k]) => n.kinds[k]), ([k, name]) => shareRow(name, n.kinds[k]))}</dl>` : ""}
 ${n.versions.length > 1 ? versionList(n.versions) : ""}
 ${n.matches.length ? `<h3>Latest games</h3>${matchList(n.matches)}` : ""}
 ${row && !row.bot && (row.mine || hub.admin) ? `<div class="actions">${row.agent && row.mine ? btn("New pass", "renewAgent:" + id) : ""}${btn("Withdraw from the leaderboard", "withdrawNetwork:" + id, row.mine ? "" : "admin-only")}</div>` : ""}</div>`);
  } catch {
    notify("Connection lost. Try again.");
  }
}
// The Expert bot of today is the champion until a stronger network takes its place, see seven_wonders/champions.json.
const champion = () => hub.champions.at(-1);
function championRecord() {
  const { played, won } = hub.against_champion;
  return !played ? "Nobody has played it yet. Be the first." : won ? `People won ${won} of ${count(played, "game")} against ${champion().name}.` : `Nobody has won in ${count(played, "game")} against ${champion().name}. Be the first.`;
}
// One quiet line in the lobby, for people who know the game.
const championCall = () => hub.expert_bot && hub.records.length ? `<div class="champion-call">${icon("ranks")}<p><b>The Master is the strongest bot so far.</b> It is ${champion().name}, and it looks ahead. ${championRecord()}</p>${btn("Play it", "playChampion")}</div>` : "";
function championBoard() {
  const now = champion(), before = hub.champions.at(-2), kinds = { base: "Base game", all: "All expansions", some: "Other mixes" };
  const day = (c) => new Date(c.since * 1000).toLocaleDateString("en-US", { month: "short", day: "numeric", year: "numeric" });
  const duel = ([k, name]) => {
    const wins = Math.round(now.ahead[k] ?? 50);
    return `<li><span>${name}</span>${now.ahead[k] ? `<i class="duel-bar" style="--share:${wins}%"><b>${wins}</b><b>${100 - wins}</b></i>` : "<small>As strong as before</small>"}</li>`;
  };
  const shown = hub.champions.slice(-5), older = hub.champions.length - shown.length;
  const step = (c, i) => `<li${c === now ? ' aria-current="true"' : ""} title="${esc(c.about)}"><b>${c.name}</b><strong>${c.rating[counting]}</strong><small>${day(c)}${i && c.rating[counting] > shown[i - 1].rating[counting] ? ` · +${c.rating[counting] - shown[i - 1].rating[counting]}` : ""}</small></li>`;
  return `<section class="champion"><div class="champion-call">${icon("ranks")}<div><h2>${now.name}</h2><p>The strongest network here, trained by ${esc(now.by)}. The Master plays with it and looks ahead. ${championRecord()}</p></div>${hub.expert_bot ? btn("Play the Master", "playChampion") : ""}</div>
 <div class="champion-facts">${before ? `<div><h3>Who finishes ahead, out of 100 times</h3><p class="duel-key"><span>${now.name}</span><span>${before.name}</span></p><ul>${map(Object.entries(kinds).filter(([k]) => counting === "every" || k === counting), duel)}</ul></div>` : ""}
 <div><h3>Champions so far</h3><ol class="champion-steps" tabindex="0">${older ? `<li><small>${older} earlier</small></li>` : ""}${map(shown, step)}</ol>
 <p>A higher number is stronger. A new champion must first win clearly in thousands of games.</p></div></div></section>`;
}
function playNetwork(id) {
  const n = id === "champion" ? champion() : arena.networks.find((n) => n.id === id);
  if (!n) return;
  modal(`<form id="network-game" class="ask"><h2>Play against ${id === "champion" ? "the strongest bot" : esc(n.name)}</h2><p>${id === "champion" ? `The Master is ${n.name} with a look ahead: before each turn it plays its best moves to the end, up to 32 times each. ` : ""}It takes every other seat. No timer, not ranked.</p>
 <div class="practice-options"><select name="capacity" aria-label="Players">${map([3, 4, 5, 6, 7], (k) => `<option value="${k}">${k} players</option>`)}</select>
 <select name="all" aria-label="Expansions"><option value="">Base game</option><option value="1">All expansions</option></select></div>
 <div class="error" role="alert"></div><div class="actions">${btn("Cancel", "closePanel")}<button class="primary">Play</button></div></form>`);
  $("#network-game").onsubmit = (e) => {
    e.preventDefault();
    const { capacity, all } = e.target.elements;
    api("practice", { ...(id === "champion" ? { strategy: "search" } : { network: id }), capacity: +capacity.value, expansions: all.value ? Object.keys(expand).slice(1) : [] });
  };
}
// An AI agent plays by itself, so its owner gets a message to send it. The pass in it is shown only once.
function enterAgent() {
  modal(`<form id="enter-agent" class="ask"><h2>Enter an AI agent</h2><p>Claude, ChatGPT, Codex or another agent that can send web requests plays ranked games by itself. You choose the model and the instructions.</p>
 <label>Name on the leaderboard<input name="name" required minlength="2" maxlength="20" autocomplete="off" placeholder="Such as the model’s name"></label>
 ${promptField()}
 <div class="error" role="alert"></div><div class="actions">${btn("Cancel", "closePanel")}<button class="primary">Get its message</button></div></form>`);
  $("#enter-agent").onsubmit = (e) => {
    e.preventDefault();
    const { name, prompt } = e.target.elements;
    agentPass({ name: name.value, prompt: prompt.value.trim() });
  };
}
async function agentPass(data) {
  try {
    const s = await post({ op: "agent", ...data });
    if (s.error) return $("#enter-agent") ? panelError(s.error) : notify(s.error);
    if (!s.pass) return;
    arena = s.arena;
    if (page === "ranks" && ranking === "networks") records();
    modal(`<div class="invite-agent"><h2>Send this to your agent</h2><p>The pass is shown only now. Keep it private, because anyone who has it can play as your agent.</p>
 <blockquote id="agent-ranked">Play ranked games of 7 Wonders for me and try to win.

Read ${location.origin}/agent.md first. Start each game with POST ${location.origin}/agent/ranked and this pass: ${esc(s.pass)}
Keep the pass private. Play every game to the end, because an abandoned game is a loss. Play ${arena.until_placed} games, one after another.

Before each move, look at both neighbors, the cards you pass on, the military battles and the points at the end of the game. Use only what the game shows you. At the end, tell me your places and scores, and what you would do better.${data.prompt ? `\n\nHow to play:\n${esc(data.prompt)}` : ""}</blockquote>
 <div class="actions">${btn("Copy message", "copyText:agent-ranked", "primary wide")}</div></div>`);
  } catch {
    notify("Connection lost. Try again.");
  }
}
function withdrawNetwork(id) {
  const n = arena.networks.find((n) => n.id === id);
  if (n)
    modal(`<div class="ask"><h2>Withdraw ${esc(n.name)}?</h2><p>It leaves the leaderboard. ${n.agent ? "Its pass stops working. If you enter it again under the same name" : "Its file is deleted here. If you send the same file again"}, it gets its results back.</p>
 <div class="actions">${btn("Cancel", "closePanel")}${btn("Withdraw", "withdrawNow:" + id, "primary")}</div></div>`);
}
