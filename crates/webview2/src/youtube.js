// Runs in every page before its own scripts, and only does something on YouTube.
//
// YouTube prefers to send AV1 video. Many graphics cards cannot decode that, and the processor then
// does it, which takes far more power. This hides AV1 from YouTube when the graphics card
// can decode VP9 and not AV1. YouTube has every video in VP9 or H.264 too, up to 4K.
(() => {
  if (!/(^|\.)youtube(-nocookie)?\.com$/.test(location.hostname)) return;
  if (!window.MediaSource || !window.VideoDecoder || !navigator.mediaCapabilities) return;

  const onGraphicsCard = async (codec) => {
    const question = { codec, codedWidth: 1920, codedHeight: 1080, hardwareAcceleration: "prefer-hardware" };
    return (await VideoDecoder.isConfigSupported(question)).supported;
  };
  // The answer takes a moment, so the last one is kept for the start of the next page.
  const key = "rustysearch-hide-av1";
  let hide = false;
  try {
    hide = localStorage.getItem(key) === "yes";
  } catch {
    // A page that YouTube embeds without storage starts without it.
  }
  Promise.all([onGraphicsCard("vp09.00.41.08"), onGraphicsCard("av01.0.09M.08")])
    .then(([vp9, av1]) => {
      hide = vp9 && !av1;
      localStorage.setItem(key, hide ? "yes" : "no");
    })
    .catch(() => {});

  const hidden = (type) => hide && /av01/i.test(type);
  const { isTypeSupported } = MediaSource;
  MediaSource.isTypeSupported = (type) => !hidden(type) && isTypeSupported.call(MediaSource, type);
  const { canPlayType } = HTMLMediaElement.prototype;
  HTMLMediaElement.prototype.canPlayType = function (type) {
    return hidden(type) ? "" : canPlayType.call(this, type);
  };
  const { decodingInfo } = MediaCapabilities.prototype;
  MediaCapabilities.prototype.decodingInfo = async function (configuration) {
    const info = await decodingInfo.call(this, configuration);
    if (!hidden(configuration?.video?.contentType)) return info;
    return { ...info, configuration, supported: false, smooth: false, powerEfficient: false };
  };
})();

// Now and then YouTube leaves a video that was just opened on its still image, with blocking ads on or off.
// Its own play button gets it going then, so this presses it, once for each video.
(() => {
  if (location.hostname !== "www.youtube.com" || window !== window.top) return;
  const READY = 5;
  let pressed = null;
  let looking = 0;
  const look = () => {
    clearInterval(looking);
    let waited = 0;
    let looks = 0;
    looking = setInterval(() => {
      const video = location.pathname === "/watch" && new URLSearchParams(location.search).get("v");
      if (!video || video === pressed || ++looks > 20) return clearInterval(looking);
      const player = document.getElementById("movie_player");
      const state = player?.getPlayerState?.();
      // A video that plays, loads or was paused once is none of this script's business any more.
      if (state > 0 && state !== READY) pressed = video;
      // A tab in the background waits until someone looks at it.
      waited = state === READY && document.visibilityState === "visible" ? waited + 1 : 0;
      if (waited < 3) return;
      pressed = video;
      player.playVideo();
    }, 1000);
  };
  document.addEventListener("DOMContentLoaded", look);
  document.addEventListener("yt-navigate-finish", look);
  document.addEventListener("visibilitychange", look);
})();
