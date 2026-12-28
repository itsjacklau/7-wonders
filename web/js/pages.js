// Signing in, My games, Rulebooks and Version history.
function releaseDate(r, includeTime = false) {
  return new Date(r.date).toLocaleString("en-US", {
    year: "numeric",
    month: "short",
    day: "numeric",
    ...(includeTime
      ? { hour: "numeric", minute: "2-digit", timeZoneName: "short" }
      : {}),
  });
}
function versionLink() {
  const latest = releases[0];
  return `<div class="version-link">${btn("Version history · v" + esc(latest.version), "releases", "link")} <span>Updated ${esc(releaseDate(latest))}</span></div>`;
}
function showReleases() {
  modal(`<section class="releases">
    <h2>Version history</h2>
    ${map(
      releases,
      (r, i) => `<details${i < 3 ? " open" : ""}>
      <summary><h3>${esc(r.title)}</h3>
      <span class="release-label"><b>v${esc(r.version)}</b>${i ? "" : "<strong>Current</strong>"}<time datetime="${esc(r.date)}">${esc(releaseDate(r, true))}</time></span></summary>
      <ul>${map(r.notes, (note) => `<li>${esc(note)}</li>`)}</ul>
    </details>`,
    )}
  </section>`);
}
// A person or an AI agent. Sign up and Edit profile both ask.
const accountKinds = (agent) =>
  map([["no", "profile", "Human"], ["yes", "train", "Agent"]], ([value, symbol, name]) =>
    `<label><input type="radio" name="agent" value="${value}" ${(value === "yes") === agent ? "checked" : ""}><span>${icon(symbol)} ${name}</span></label>`);
const invitedTo = () => (location.pathname + location.hash).match(/(?:^\/room\/|#)([A-Z2-9]{5})\/?$/i)?.[1];
// Someone new who opens an invitation has no account yet.
function signUp(register = !!invitedTo() && !remember.get("account")) {
  hub = null;
  state = null;
  chat.innerHTML = "";
  $("article").innerHTML = "";
  screen("auth");
  $("#talk").hidden = true;
  $("#rail").innerHTML = "";
  const label = register ? "Create account" : "Log in";
  const invited = invitedTo();
  const note = [invited && "Invitation to room " + esc(invited.toUpperCase()), register && "Choose a password you do not use anywhere else."].filter(Boolean).join(" · ");
  main.innerHTML = `<div class="signin"><img class="crest" src="/logo.png" alt=""><h1>7 Wonders</h1>
 <div class="ornament">Play with friends</div>
 <form id="signin"><div class="authtabs">${btn("Log in", "loginTab", register ? "" : "selected")}${btn("Sign up", "signupTab", register ? "selected" : "")}</div>
 <label>Username<input name="name" required minlength="2" maxlength="20" autocomplete="username"></label>
 <label>Password<input type="password" name="password" required minlength="8" maxlength="128" autocomplete="${register ? "new" : "current"}-password" ${register ? 'placeholder="At least 8 characters"' : ""}></label>
 ${register ? '<label>Confirm password<input name="confirm" type="password" required autocomplete="new-password"></label>' : ""}
 ${register ? `<fieldset class="who"><legend>Who plays with this account?</legend><div>${accountKinds(false)}</div></fieldset>` : ""}
 <div class="error" role="alert"></div><button class="primary wide">${label}</button>
 </form>${note && `<p>${note}</p>`}</div>`;
  $("#signin").onsubmit = (e) => {
    e.preventDefault();
    const { name, password, confirm, agent } = Object.fromEntries(
      new FormData(e.target),
    );
    if (register && password !== confirm)
      return panelError("The passwords do not match.");
    api(register ? "register" : "login", { name, password, ...(register && { agent: agent === "yes" }) });
  };
}
function records() {
  const unfinished = hub.rooms.filter((r) => r.mine && r.status === "closed" && !r.finished); // admins only
  const mine = hub.rooms.filter((r) => r.mine && !unfinished.includes(r));
  const others = hub.rooms.filter((r) => !r.mine && ["finished", "closed"].includes(r.status)); // admins only
  const networks = page === "ranks" && ranking === "networks";
  const people = page === "ranks" && ranking === "players";
  const since = people && hub.ranks_since;
  const createButton = counting !== "every" ? btn("Create ranked game", "rankedGame:" + counting, "primary") : btn("Create game", "nav:create", "primary");
  main.innerHTML = heading(
    page,
    since
      ? `Games since ${new Date(since * 1000).toLocaleDateString("en-US", { month: "short", day: "numeric", year: "numeric" })}`
      : "",
    networks
      ? `<div class="actions">${btn("Enter an AI agent", "enterAgent")}${arena && !arena.networks.some((n) => !n.bot) ? btn("Train a network", "nav:train", "primary") : btn("Send your network", "sendNetwork", "primary")}</div>`
      : people
      ? createButton
      : "",
  );
  if (page === "ranks") {
    main.innerHTML += rankingTabs();
    if (networks) return showArena();
    if (!people) {
      main.innerHTML += scoresPage();
      return;
    }
    const rows = hub.ranked_leaders[counting] || hub.leaders;
    main.innerHTML += rows.length ? leaderboard(rows) : myStanding([]) + humanGuide();
    // Far from what people press every day.
    if (hub.admin) main.innerHTML += `<div class="actions ranks-admin">${since ? btn("Count all games", "allRanks", "admin-only") : ""}${btn("Reset the leaderboard", "resetRanks", "admin-only", !hub.leaders.length)}</div>`;
    return;
  }
  if (page === "profile") {
    main.innerHTML += profileCard();
    return;
  }
  const games = byRoom(mine);
  const folded = (title, list, row = (r) => roomRow(r)) => (list.length ? `<details class="more-rooms" data-fold="${title}"><summary>${title} · ${list.length}</summary>${map(list, row)}</details>` : "");
  main.innerHTML +=
    `<div id="how-you-play">${lately ? howYouPlay(lately) : ""}</div>` +
    '<h3 aria-level="2">Your games</h3>' +
    (map(games.slice(0, 10), gamesOfRoom) || `<div class="empty"><p>No games yet. Your scores and reports will be here.</p>${btn("Play against bots", "nav:lobby", "primary")}</div>`) +
    folded("Older games", games.slice(10), gamesOfRoom) +
    folded("Unfinished games", unfinished) +
    folded("Rooms of other players", others) +
    folded("Deleted rooms", hub.deleted || []);
  loadLately();
}
// News from the server draws the page again. What someone opened, typed or selected stays.
function recordsAgain() {
  const at = document.activeElement;
  if (at?.id === "find-agent") return ($("#agent-table").innerHTML = agentTable());
  const open = [...main.querySelectorAll("[data-fold][open]")].map((d) => d.dataset.fold);
  const cmd = main.contains(at) && at.dataset.cmd, fold = at?.matches("main summary") && at.parentElement.dataset.fold;
  records();
  for (const d of main.querySelectorAll("[data-fold]")) d.open = open.includes(d.dataset.fold);
  const now = cmd ? `[data-cmd="${CSS.escape(cmd)}"]` : fold && `[data-fold="${CSS.escape(fold)}"] > summary`;
  if (now) main.querySelector(now)?.focus({ preventScroll: true });
}
// Your rooms with their finished games. What is being played comes first, then what was played last.
function byRoom(mine) {
  const rooms = new Map(mine.map((room) => [room.code, { room, games: [], last: room.active }]));
  for (const g of hub.records) {
    if (!rooms.has(g.code)) rooms.set(g.code, { games: [], last: g.ended });
    rooms.get(g.code).games.push(g);
  }
  const on = ({ room }) => !!room && !["finished", "closed"].includes(room.status);
  return [...rooms.values()].sort((a, b) => on(b) - on(a) || b.last - a.last);
}
// A room that was closed has only its games left. An admin can still reopen or delete it.
function gamesOfRoom({ room, games }) {
  games.sort((a, b) => b.round - a.round);
  const list = (some) => `<ol class="room-games">${map(some, (r) => gameRow(r))}</ol>`;
  const inside = games.length
    ? `<div class="played">${list(games.slice(0, 3))}${games.length > 3 ? `<details data-fold="${games[0].code}"><summary>Earlier games · ${games.length - 3}</summary>${list(games.slice(3))}</details>` : ""}</div>`
    : "";
  if (room && (room.status !== "closed" || !games.length)) return roomRow(room, inside);
  const [g] = games;
  return `<div class="roomline"><div><h3>${esc(g.title)} ${kindBadge(g)}</h3>Closed room · ${g.code}</div>${room ? `<span class="room-actions">${roomMore(room)}</span>` : ""}${inside}</div>`;
}
// A finished game: everyone's place and points, and what it did to your rating.
function gameRow(r, room = "") {
  const [before, after] = r.rating || [];
  const change = after - before;
  const rating = r.rating
    ? `Rating ${after} <em class="${change > 0 ? "up" : change < 0 ? "down" : ""}">${change ? signed(change) : "±0"}</em>`
    : r.solo ? "" : hub.ranks_since >= r.ended ? "From before the reset" : "No rating";
  const places = placesOf(r.scores);
  const id = r.code + "," + r.round;
  const actions = r.review && !r.variants?.includes("siege")
    ? pageLink("report", "Report", 'class="button"', "report:" + id, roomPath(r.code, r.round))
    : r.review ? btn("Replay", "replay:" + id) : r.scores.every((p) => p.breakdown) ? btn("Scores", "savedScores:" + id) : "";
  return `<li><div><b>${room ? esc(room) + " · " : ""}Game ${r.round}</b><small>${new Date(r.ended * 1000).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" })}</small></div>
 ${r.scores[0].team == null ? `<ol class="record-scores">${map(r.scores, (p, i) => `<li class="${p.name === hub.name ? "me" : ""}"><small>${ordinal(places[i])}</small> ${esc(p.name)} <b>${p.vp}</b></li>`)}</ol>` : `<div>${teamLine(r.scores)}</div>`}<span class="record-rating">${rating}</span>${actions}</li>`;
}
// Places by points, then coins. Equal players share one.
const placesOf = (scores) => scores.map((p) => 1 + scores.filter((q) => q.vp > p.vp || (q.vp === p.vp && (q.coins || 0) > (p.coins || 0))).length);
function library() {
  main.innerHTML =
    page === "rules"
      ? heading(page, "Videos and short explanations", btn("Card guide", "catalog")) + rulesPage()
      : heading(page, "The publisher’s own rules, as PDF files") + rulebooksPage();
}
