// Runs in every page before its own scripts, and only does something on YouTube.
//
// A video that nobody sees is still downloaded and kept in memory at its full size, only for its sound.
// This asks YouTube for the smallest picture while its tab is hidden, and for the old one afterwards.
(() => {
  if (window !== top || !/^(www|m|music)\.youtube\.com$/.test(location.hostname)) return;
  // People often go right back.
  const PATIENCE = 10_000;
  // YouTube remembers the last quality for other videos here. That must stay what the user chose.
  const KEY = "yt-player-quality";

  let timer = 0;
  let before = null;
  const player = () => {
    const player = document.getElementById("movie_player");
    return player?.setPlaybackQualityRange ? player : null;
  };
  const choose = (player, quality) => {
    const stores = [localStorage, sessionStorage].map((store) => [store, store.getItem(KEY)]);
    player.setPlaybackQualityRange(quality, quality);
    for (const [store, value] of stores) {
      if (value === null) store.removeItem(KEY);
      else store.setItem(KEY, value);
    }
  };
  const shrink = () => {
    const found = player();
    if (!found || !document.hidden || document.pictureInPictureElement) return;
    before ??= found.getPreferredQuality?.() || "auto";
    choose(found, "tiny");
  };

  document.addEventListener("visibilitychange", () => {
    clearTimeout(timer);
    if (document.hidden) {
      timer = setTimeout(shrink, PATIENCE);
    } else if (before !== null) {
      const quality = before;
      before = null;
      const found = player();
      if (found) choose(found, quality);
    }
  });
  // The next video of a playlist starts at the usual quality.
  document.addEventListener("loadeddata", () => before !== null && shrink(), true);
})();
