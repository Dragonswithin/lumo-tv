// SPDX-License-Identifier: GPL-2.0-or-later
// Fills the temporary Immich of lab/immich.py. It runs in the container of the server and speaks to it by
// the public interface. The password comes in the environment. It ends when every picture that Player
// asks for and the copy of a video are ready, and it checks the one thing that Player does only with thousands of photos: the
// second step of a list.
import { readFile } from "node:fs/promises";

const base = "http://127.0.0.1:2283/api";
let key = "";

async function ask(method, path, body) {
  const headers = key ? { authorization: `Bearer ${key}` } : {};
  if (body && !(body instanceof FormData)) {
    headers["content-type"] = "application/json";
    body = JSON.stringify(body);
  }
  const reply = await fetch(base + path, { method, headers, body });
  const text = await reply.text();
  if (!reply.ok) throw new Error(`${method} ${path}: ${reply.status} ${text.slice(0, 300)}`);
  return text ? JSON.parse(text) : null;
}

async function wait(what, check) {
  for (let left = 240; left > 0; left--) {
    if (await check().catch(() => false)) return;
    await new Promise((done) => setTimeout(done, 250));
  }
  throw new Error(`Waited too long for ${what}`);
}

const login = { email: "ada@example.org", password: process.env.LAB_PASSWORD };
await wait("the server", async () => (await ask("GET", "/server/ping")).res === "pong");
await ask("POST", "/auth/admin-sign-up", { ...login, name: "Ada" });
key = (await ask("POST", "/auth/login", login)).accessToken;

const ids = {};
for (const [name, time] of [
  ["wide.jpg", "2024-06-01T10:00:00.000Z"],
  ["turned.jpg", "2024-06-02T10:05:00.000Z"],
  ["long.jpg", "2024-05-31T12:00:00.000Z"],
  ["small.png", "2022-12-29T08:30:00.000Z"],
  ["hidden.jpg", "2024-06-03T10:00:00.000Z"],
  ["gone.jpg", "2024-06-04T10:00:00.000Z"],
  ["film.mp4", "2024-06-05T10:00:00.000Z"],
  ["hevc.mp4", "2021-02-03T10:00:00.000Z"],
  ["h264.mp4", "2021-02-02T10:00:00.000Z"],
  ["other.mkv", "2021-02-01T10:00:00.000Z"],
]) {
  const form = new FormData();
  form.set("assetData", new Blob([await readFile(`/pictures/${name}`)]), name);
  for (const [field, value] of Object.entries({
    deviceAssetId: name, deviceId: "lab", filename: name, fileCreatedAt: time, fileModifiedAt: time,
  })) form.set(field, value);
  ids[name] = (await ask("POST", "/assets", form)).id;
}
const all = Object.values(ids);
const preview = async (id) =>
  (await fetch(`${base}/assets/${id}/thumbnail?size=preview`, { headers: { authorization: `Bearer ${key}` } })).ok;
await wait("the pictures", async () => (await Promise.all(all.map(preview))).every(Boolean));

const original = (await readFile("/pictures/hevc.mp4")).length;
await wait("the copy of a video", async () => {
  const headers = { authorization: `Bearer ${key}`, range: "bytes=0-0" };
  const reply = await fetch(`${base}/assets/${ids["hevc.mp4"]}/video/playback`, { headers });
  await reply.arrayBuffer();
  return reply.status === 206 && !reply.headers.get("content-range").endsWith(`/${original}`);
});

await ask("PUT", `/assets/${ids["turned.jpg"]}`, { isFavorite: true });
await ask("PUT", `/assets/${ids["wide.jpg"]}`, { description: "At the pier" });
await ask("PUT", "/assets", { ids: [ids["hidden.jpg"]], visibility: "archive" });
const of = (...names) => names.map((name) => ids[name]);
await ask("POST", "/albums", { albumName: "Winter", assetIds: of("small.png") });
const harbor = await ask("POST", "/albums", {
  albumName: "Harbor", assetIds: of("wide.jpg", "turned.jpg", "long.jpg", "hidden.jpg", "gone.jpg", "film.mp4"),
});
await ask("PATCH", `/albums/${harbor.id}`, { order: "asc" });
await ask("DELETE", "/assets", { ids: of("gone.jpg") });

// The same question as in player/src/immich/catalog.rs, only with fewer photos at once.
const wish = {
  filter: { type: { in: ["IMAGE", "VIDEO"] }, visibility: { eq: "timeline" }, trashedAt: { eq: null } },
  orderBy: { field: "localDateTime", direction: "desc" }, withExif: true, size: 5,
};
const first = (await ask("POST", "/search/metadata", wish)).assets;
const second = (await ask("POST", "/search/metadata", { ...wish, cursor: first.nextCursor })).assets;
const names = [...first.items, ...second.items].map((photo) => photo.originalFileName).join(" ");
if (names !== "film.mp4 turned.jpg wide.jpg long.jpg small.png hevc.mp4 h264.mp4 other.mkv" || second.nextCursor) throw new Error(`Two steps: ${names}`);
console.log("ready");
