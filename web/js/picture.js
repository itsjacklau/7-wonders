// The picture of a finished game to share: the winner's Wonder at night, the places and everyone's points.
const loadImage = async (address) => {
  const image = new Image();
  image.src = address;
  // A photo can be gone. The picture then does without it.
  return image.decode().then(() => image, () => null);
};
async function storyPicture(s) {
  const { best, steps, rows } = storyOf(s);
  const winner = rows[0].seat;
  const faceOf = (seat) => s.players[seat].avatar ?? seat;
  const [view, logo, faces, ...photos] = await Promise.all(
    [nightView(s.cities[winner].wonder), "/logo.png", "/art/faces.webp", ...rows.map((c) => photoAddress(faceOf(c.seat)))].map((address) => address && loadImage(address)),
  );
  // Twice the size of a link preview, so that it stays sharp on a phone.
  const canvas = Object.assign(document.createElement("canvas"), { width: 2400, height: 1260 }),
    ink = canvas.getContext("2d");
  ink.scale(2, 2);
  const gold = "#f1d396", ivory = "#fff8e6", pale = "#cfc8b8", night = "#0b1220";
  const text = "Figtree, sans-serif", title = "Marcellus, Figtree, serif";
  // Writes on one line of at most `room`: smaller first, then without its end.
  const write = (words, x, y, size, { font = text, weight = 500, color = ivory, align = "left", room = 1200 } = {}) => {
    const wide = () => ((ink.font = `${weight} ${size}px ${font}`), ink.measureText(words).width > room);
    for (const least = size * 0.6; size > least && wide(); ) size--;
    while (wide()) words = words.slice(0, -2) + "…";
    ink.fillStyle = color;
    ink.textAlign = align;
    ink.fillText(words, x, y);
    return ink.measureText(words).width;
  };
  const fade = (x0, y0, x1, y1, ...stops) => {
    const paint = ink.createLinearGradient(x0, y0, x1, y1);
    stops.forEach(([at, alpha]) => paint.addColorStop(at, `rgb(11 18 32 / ${alpha})`));
    ink.fillStyle = paint;
    ink.fillRect(0, 0, 1200, 630);
  };
  const round = (image, x, y, r, cut = [0, 0, image.width, image.height]) => {
    ink.save();
    ink.beginPath();
    ink.arc(x, y, r, 0, 7);
    ink.clip();
    ink.drawImage(image, ...cut, x - r, y - r, 2 * r, 2 * r);
    ink.restore();
  };

  ink.fillStyle = night;
  ink.fillRect(0, 0, 1200, 630);
  if (view) {
    const height = (1020 * view.height) / view.width, scale = Math.max(1, 630 / height);
    ink.drawImage(view, 690 - 510 * scale, 0, 1020 * scale, height * scale);
  }
  fade(170, 0, 800, 0, [0, 1], [0.45, 0.82], [1, 0]);
  fade(0, 300, 0, 630, [0, 0], [1, 0.9]);

  // The border of the printed cards, above and below.
  ink.strokeStyle = "#b98a2f";
  ink.lineWidth = 1.2;
  for (const y of [10, 608])
    for (let x = 0; x < 1200; x += 15) {
      ink.save();
      ink.translate(x, y);
      ink.scale(1.25, 1.2);
      ink.stroke(new Path2D("M0 9h12M1.5 9V1.5h7.5v5H5V4.5"));
      ink.restore();
    }

  // Our name, and where to play when the server has a name of its own.
  const home = /[a-z]\.[a-z]/.test(location.hostname) && location.host;
  if (logo) round(logo, 78, 70, 28);
  write("7 Wonders", 120, home ? 68 : 81, 34, { font: title, weight: 400 });
  if (home) write(home, 120, 94, 19, { color: gold });

  // Who won. In a siege the table wins or loses together, so nobody gets the laurel or the gold.
  const [head, note] = resultText(s, rows);
  const left = s.siege ? 50 : 206;
  if (!s.siege) {
    ink.save();
    ink.translate(50, 112);
    ink.scale(5.6, 5.6);
    ink.fillStyle = gold;
    ink.fill(new Path2D(paths.laurel));
    ink.restore();
    write(String(sideTotal(rows, rows[0]).points), 117, 193, 46, { weight: 700, align: "center", room: 84 });
  }
  ink.shadowColor = night;
  ink.shadowBlur = 24;
  write(head, left, 184, 72, { font: title, weight: 400, room: 720 - left });
  const game = s.variants?.length ? ruleNames(s.variants) : mixOf(s.expansions.filter((k) => k !== "base"));
  write([note || `${rows.length} players`, game].join(" · "), left, 220, 22, { color: pale, room: 660 - left });
  ink.shadowBlur = 0;

  const places = rowPlaces(rows), step = Math.min(74, 318 / rows.length), size = 18 + step / 7;
  rows.forEach((c, k) => {
    const y = 268 + step * (k + 0.5), r = step / 2.6, first = !s.siege && places[k] === 1;
    if (k) {
      ink.fillStyle = "#f1d39626";
      ink.fillRect(50, y - step / 2, 430, 1);
    }
    write(String(places[k]), 60, y + 8, 22, { weight: 600, color: gold, align: "center" });
    ink.fillStyle = seatColors[c.seat];
    ink.beginPath();
    ink.arc(108, y, r + 2.5, 0, 7);
    ink.fill();
    const face = faceOf(c.seat);
    if (photos[k]) round(photos[k], 108, y, r);
    else if (faces && typeof face === "number") round(faces, 108, y, r, [(face % 8) * 112, Math.floor(face / 8) * 112, 112, 112]);
    const wide = write(c.name, 148, y + 8, size, { weight: first ? 700 : 500, color: first ? gold : ivory, room: 180 });
    write(cityName(c.wonder), 160 + wide, y + 8, 18, { color: pale, weight: 400, room: 262 - wide });
    write(String(c.breakdown.total), 478, y + 9, size + 3, { weight: 700, color: first ? gold : ivory, align: "right" });
  });

  // Everyone's points through the three Ages, without the drafts before them.
  const turns = steps.filter((e) => e.age);
  const box = { x: 560, y: 396, w: 584, h: 190 };
  ink.fillStyle = "#0b1220c4";
  ink.strokeStyle = "#f1d39680";
  ink.lineWidth = 1;
  ink.beginPath();
  ink.roundRect(box.x, box.y, box.w, box.h, 12);
  ink.fill();
  ink.stroke();
  const all = turns.flatMap((e) => e.points), top = Math.max(...all, 1), low = Math.min(...all, 0);
  const x = (k) => box.x + 18 + ((box.w - 36) * k) / (turns.length - 1), y = (v) => box.y + 152 - (94 * (v - low)) / (top - low);
  for (const [age, color] of [[1, "#b98549"], [2, "#5f93bd"], [3, "#a86cba"]]) {
    const from = turns.findIndex((e) => e.age === age), to = turns.findLastIndex((e) => e.age === age);
    if (from < 0) continue;
    const start = from ? x(from - 0.5) : x(0), end = to < turns.length - 1 ? x(to + 0.5) : x(to);
    ink.fillStyle = color + "40";
    ink.fillRect(start + 1, box.y + 50, end - start - 2, 106);
    write("Age " + numerals[age], (start + end) / 2, box.y + 177, 16, { font: title, weight: 400, color: gold, align: "center" });
  }
  ink.lineJoin = "round";
  for (const { seat } of [...rows].reverse()) {
    ink.strokeStyle = ink.fillStyle = seatColors[seat];
    ink.lineWidth = seat === winner ? 5 : 3;
    ink.beginPath();
    turns.forEach((e, k) => ink.lineTo(x(k), y(e.points[seat])));
    ink.stroke();
    ink.beginPath();
    ink.arc(x(turns.length - 1), y(turns.at(-1).points[seat]), seat === winner ? 7 : 5, 0, 7);
    ink.fill();
  }
  if (best) write(`Best move: ${best.move} by ${s.cities[best.i].name}, +${count(best.gain, "point")}`, box.x + 18, box.y + 33, 20, { weight: 600, room: box.w - 36 });
  return canvas;
}
async function sharePicture(s) {
  await document.fonts.ready;
  const canvas = await storyPicture(s);
  const blob = await new Promise((done) => canvas.toBlob(done, "image/jpeg", 0.92));
  const file = new File([blob], `game-${s.code}.jpg`, { type: "image/jpeg" });
  const save = () => {
    download(blob, file.name);
    notify("Picture saved");
  };
  if (!navigator.canShare?.({ files: [file] }) || !matchMedia("(pointer: coarse)").matches) return save();
  // Closing the share sheet is not an error. A phone can refuse to open it when the pictures took long to load.
  return navigator.share({ files: [file] }).catch((error) => error.name === "AbortError" || save());
}
