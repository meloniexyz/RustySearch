// Checks hidden-video.js with a stand-in for YouTube's player, which needs a normal PC. Needs Playwright.
//   node try-hidden-video.mjs
import assert from "node:assert";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
const { chromium } = createRequire(import.meta.url)("playwright");
const script = readFileSync(new URL("../crates/webview2/src/hidden-video.js", import.meta.url), "utf8");

const PAGE = `<!doctype html><div id="movie_player"><video></video></div><script>
  const player = document.getElementById("movie_player");
  player.chosen = [];
  player.getPreferredQuality = () => player.quality ?? "auto";
  // YouTube writes down every choice, which must not reach the user's other videos.
  player.setPlaybackQualityRange = (quality) => {
    player.quality = quality;
    player.chosen.push(quality);
    localStorage.setItem("yt-player-quality", quality);
  };
  let hidden = false;
  Object.defineProperty(document, "hidden", { get: () => hidden });
  window.hide = (value) => { hidden = value; document.dispatchEvent(new Event("visibilitychange")); };
</script>`;
const browser = await chromium.launch();
const page = await browser.newPage();
await page.clock.install();
await page.addInitScript(script);
await page.route("**/*", (route) => route.fulfill({ contentType: "text/html", body: PAGE }));
const chosen = () => page.evaluate(() => [player.chosen, localStorage.getItem("yt-player-quality")]);
await page.goto("https://www.youtube.com/watch?v=test");

await page.evaluate(() => hide(true));
await page.clock.runFor(5000);
await page.evaluate(() => hide(false));
await page.clock.runFor(20000);
assert.deepEqual(await chosen(), [[], null], "someone who comes right back sees no change");

await page.evaluate(() => { player.quality = "hd1080"; hide(true); });
await page.clock.runFor(11000);
assert.deepEqual(await chosen(), [["tiny"], null]);
await page.evaluate(() => document.querySelector("video").dispatchEvent(new Event("loadeddata")));
assert.deepEqual(await chosen(), [["tiny", "tiny"], null], "the next video is small too");
await page.evaluate(() => hide(false));
assert.deepEqual(await chosen(), [["tiny", "tiny", "hd1080"], null], "the user's choice is back");

await page.goto("https://example.com/");
await page.evaluate(() => hide(true));
await page.clock.runFor(11000);
assert.deepEqual(await chosen(), [[], null], "other sites are left alone");
await browser.close();
console.log("hidden-video.js works");
