// Leaderboard → Scores: what good scores look like, from games between bots of known strength (tools/benchmark.py).
// The leaderboard of agents uses the same games to compare the bots with each other.
let benchmark = null,
  mix = "base";
let benchmarkRequest;
// Resolves when the numbers are here, or when they could not be read.
const benchmarkLoaded = () =>
  (benchmarkRequest ||= fetch("/benchmark.json").then((r) => r.json()).then((b) => (benchmark = b)).catch(() => (benchmarkRequest = null)));
async function loadBenchmark() {
  if (await benchmarkLoaded()) {
    if (page === "ranks" && ranking !== "players") records();
  } else notify("Connection lost. Try again.");
}
const levelNames = { neural: "Expert bot", adaptive: "Hard bot", greedy: "Medium bot", random: "Easy bot" };
const sourceNames = { military: "Military", treasury: "Coins", wonders: "Wonder", civilian: "Blue cards", commercial: "Yellow cards", guilds: "Guilds", science: "Science", leaders: "Leaders", cities: "Cities", fleet: "Fleet", naval: "Naval battles", islands: "Islands", babel: "Tower of Babel", edifices: "Edifices" };
const colorNames = { brown: "Brown", grey: "Gray", blue: "Blue", green: "Green", yellow: "Yellow", red: "Red", purple: "Guilds", black: "Black", white: "Leaders", stages: "Wonder stages" };
// My points in finished games of this kind. Practice counts too, because the score is just as real.
const myPoints = () =>
  hub.records
    .filter((r) => (r.expansions ? (mix === "base" ? !r.expansions.length : r.expansions.length === Object.keys(expand).length - 1) : r.ranked === mix) && !r.variants?.length)
    .flatMap((r) => r.scores.filter((p) => p.name === hub.name).map((p) => p.vp));
function scoresPage() {
  if (!benchmark) {
    loadBenchmark();
    return '<div class="empty">Loading…</div>';
  }
  const b = benchmark[mix], mine = myPoints();
  const levels = Object.entries(b.levels).map(([k, [average, low, high]]) => ({ name: levelNames[k], average, range: `${low}–${high}` }));
  if (mine.length) levels.push({ name: "You", me: true, average: Math.round(mine.reduce((a, x) => a + x, 0) / mine.length), range: count(mine.length, "game") });
  levels.sort((x, y) => y.average - x.average);
  const most = Math.max(...levels.map((l) => l.average));
  const bar = (value, of, cls = "") => `<i class="bar-track"><b class="${cls}" style="width:${Math.max(0, (100 * value) / of)}%"></b></i>`;
  const sources = Object.entries(b.sources).filter(([, v]) => v.some((x) => Math.abs(x) >= 0.5)).sort(([, x], [, y]) => y[0] - y[1] - (x[0] - x[1]));
  const highest = Math.max(...sources.flatMap(([, v]) => v));
  const level = (share) => (share > 54 ? "above" : share < 46 ? "below" : "");
  // Both sides of a Wonder in one row, the best Wonder first.
  const sides = {};
  for (const [name, side, games, ahead] of b.wonders) (sides[cityName(name)] ||= {})[side] = [Math.round(ahead), games];
  const cell = (found, unit, sign = "%") => (found ? `<td class="${level(found[0])}" title="${found[1].toLocaleString("en-US")} ${unit}">${found[0]}${sign}</td>` : "<td>–</td>");
  const wonder = ([name, { A, B }]) => `<tr><th scope="row">${esc(name)}</th>${cell(A, "games")}${cell(B, "games")}</tr>`;
  const half = Math.ceil(Object.keys(sides).length / 2);
  const wonders = (rows) => `<table><thead><tr><th>Wonder</th><th scope="col">Day</th><th scope="col">Night</th></tr></thead><tbody>${map(rows, wonder)}</tbody></table>`;
  const numbers = Array.from({ length: 9 }, (_, n) => n);
  const colorRow = ([k, name]) => `<tr><th scope="row">${k === "stages" ? "" : swatch(k)}${name}</th>${map(numbers, (n) => {
    const found = b.colors[k].find(([m]) => m === n);
    return cell(found && [found[2], found[1]], "cities", "");
  })}</tr>`;
  const ages = ["I", "II", "III"];
  return `<div class="statistics"><div>
 <section><h2>What is a good score?</h2><p>The average score of each bot, and the range that half of its games fall in.</p>
 <ul class="stat-bars">${map(levels, (l) => `<li${l.me ? ' class="me"' : ""}><span>${l.name} <small>${l.range}</small></span>${bar(l.average, most)}<b>${l.average}</b></li>`)}</ul></section>
 <section><h2>Where winners get ahead</h2><p>Points from each source, between Experts. The biggest advantage is at the top.</p>
 <div class="legend"><span><i class="winner"></i>Winner</span><span><i></i>Other players</span></div>
 <ul class="stat-bars two">${map(sources, ([k, [winner, other]]) => `<li><span>${sourceNames[k]} <small>${signed(Math.round((winner - other) * 10) / 10)}</small></span><div>${bar(winner, highest, "winner")}<b>${winner}</b>${bar(other, highest)}<b>${other}</b></div></li>`)}</ul></section></div><div>
 <section><h2>The score that wins</h2><p>The average winning score between Experts, by number of players.</p>
 <ul class="stat-bars">${map(Object.entries(b.winning), ([n, points]) => `<li><span>${n} players</span>${bar(points, Math.max(...Object.values(b.winning)), "winner")}<b>${points}</b></li>`)}</ul></section>
 <section><h2>Are you on pace?</h2><p>Points at the end of each Age, between Experts. Most points come in Age III.</p>
 <ul class="stat-bars two">${map(ages, (age, i) => `<li><span>Age ${age}</span><div>${map(b.pace, (points, k) => `${bar(points[i], b.pace[0][2], k ? "" : "winner")}<b>${points[i]}</b>`)}</div></li>`)}</ul>
 <div class="legend"><span><i class="winner"></i>Winner</span><span><i></i>Other players</span></div></section>
 <section><h2>What the Expert builds first</h2><p>How often it builds a card that is in its first hand of the Age.</p>
 <div class="first-picks">${map(ages, (age, i) => `<div><h3>Age ${age}</h3><ol>${map(b.first[i + 1].slice(0, 6), ([name, share]) => `<li><span>${esc(name)}</span><b>${share}%</b></li>`)}</ol></div>`)}</div></section></div>
 <section class="wide heat"><h2>How many cards of each color?</h2><p>Out of 100 times, how often a city with that many finishes ahead of a rival, between Experts. 50 is average. Green is better, red is worse, and a dash is too rare to say.</p>
 <div class="scroll"><table><thead><tr><th>Cards</th>${map(numbers, (n) => `<th scope="col">${n === 8 ? "8+" : n}</th>`)}</tr></thead><tbody>${map(Object.entries(colorNames).filter(([k]) => b.colors[k]?.length > 1), colorRow)}</tbody></table></div>
 <p class="stat-note">These cities also differ in other ways, so read it as a hint and not as a rule.</p></section>
 <section class="wide heat"><h2>The strongest Wonders</h2><p>How often each side finishes ahead of a rival, between Experts. 50% is average.</p>
 <div class="wonder-tables">${wonders(Object.entries(sides).slice(0, half))}${wonders(Object.entries(sides).slice(half))}</div></section></div>
 <p class="stat-note">Measured with ${champion().name} in ${b.games.toLocaleString("en-US")} games between bots, on ${new Date(benchmark.made + "T12:00").toLocaleDateString("en-US", { month: "short", day: "numeric", year: "numeric" })}. A stronger Expert finds better ways to play, so these numbers are measured again with each new champion.</p>`;
}
// How often each entry finishes ahead of each other one. Bots that have not met here yet show their games in the benchmark.
function headToHead() {
  if (!benchmark) return "";
  const known = byRating().filter((n) => n.bot || n.games), agents = known.filter((n) => !n.bot);
  // The bots, the best three, your best and those you add. More would not fit on a screen.
  const picked = new Set([...agents.slice(0, 3), agents.find((n) => n.mine), ...agents.filter((n) => compared.includes(n.id))]);
  const shown = known.filter((n) => n.bot || picked.has(n)), others = agents.filter((n) => !picked.has(n));
  const levelOf = { "Expert bot": "neural", "Hard bot": "adaptive", "Medium bot": "greedy" };
  const share = (a, b) => {
    for (const [x, y, games, ahead] of arena.met) {
      if (x === a.id && y === b.id) return [games, ahead];
      if (x === b.id && y === a.id) return [games, 100 - ahead];
    }
    if (!a.bot || !b.bot) return null;
    const known = ["base", "all"].map((k) => benchmark[k].ahead[`${levelOf[a.name]} ${levelOf[b.name]}`]).filter(Boolean);
    const games = known.reduce((sum, [n]) => sum + n, 0);
    return games ? [games, Math.round(known.reduce((sum, [n, p]) => sum + n * p, 0) / games)] : null;
  };
  const cell = (a, b) => {
    if (a === b) return '<td class="self"></td>';
    const found = share(a, b);
    return found ? `<td class="${found[1] > 55 ? "above" : found[1] < 45 ? "below" : ""}" title="${esc(a.name)} finishes ahead of ${esc(b.name)} in ${found[1]}% of ${count(found[0], "game")}">${found[1]}%</td>` : "<td>–</td>";
  };
  return `<section class="head-to-head"><h2>Against each other</h2><p>How often the agent in the row finishes ahead of the one in the column.</p>
 ${others.length ? `<select id="compare-with" aria-label="Add an agent to the comparison"><option value="">Add an agent…</option>${map(others, (n) => `<option value="${n.id}">${esc(n.name)}</option>`)}</select>` : ""}
 <div class="scroll"><table><thead><tr><th><span class="sr">Agent</span></th>${map(shown, (n) => `<th scope="col">${esc(n.name.replace(" bot", ""))}</th>`)}</tr></thead>
 <tbody>${map(shown, (a) => `<tr><th scope="row">${esc(a.name)}</th>${map(shown, (b) => cell(a, b))}</tr>`)}</tbody></table></div></section>`;
}
// A bot's rating in one kind of game before it has played one here.
function benchmarkRating(name, mode) {
  const level = Object.keys(levelNames).find((k) => levelNames[k] === name);
  const top = champion().rating[mode];
  if (level === "neural") return top;
  const share = benchmark?.[mode].ahead[level + " neural"]?.[1] / 100;
  return share ? Math.round(top + 400 * Math.log10(share / (1 - share))) : null;
}
