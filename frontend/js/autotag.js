// Clipshare SPA: autotag.js
// The "Tag automatically" button in the tag picker bar (upload and clip editing),
// to the right of the search. Normal button with a fixed text (nothing slides out,
// so the bar doesn't rearrange on hover). The result ("Added 3 tags")
// and errors show up below the bar for a few seconds.
// The backend (POST /api/autotag) uses the Discord bot's reports to find out what the
// clip author was playing at that time and who was in voice with them, and returns matching tags.
// Here we just add them to the tag picker, as if the user put them there.
// They're only saved together with the clip (Save button), until then they can be removed.
// Files load in a fixed order (see spa.html) and share one global scope.
"use strict";

// button, status = elements from spa.html, picker = tag picker (createTagPicker).
// getRequest() returns { discord_uid, start, end } (times as ISO text),
// or { error: "text" } when the clip doesn't have the needed data yet.
// onApplied() is called after the tags are added to the picker.
// The backend returns an error as a code (e.g. {"error": "autotagging_failed"}).
// We translate the code with js/lang; unknown code or lost connection -> generic message.
const AUTOTAG_ERROR_CODES = ["invalid_discord_uid", "invalid_time", "invalid_range", "autotagging_failed"];

function autotagErrorText(err) {
  const code = err.data?.error;
  if (AUTOTAG_ERROR_CODES.includes(code)) return tx(`autotag.error.${code}`);
  return tx("autotag.err", { msg: err.message });
}

// How long the result ("Added 3 tags") is visible below the bar.
const AUTOTAG_RESULT_MS = 4000;

function setupAutotagButton({ button, status, picker, getRequest, onApplied }) {
  let request = 0;    // protection against a late response for the previous clip
  let resultTimer = 0;

  // Button state: "idle" or "busy" (spinner instead of the icon, same text
  // so the button doesn't change its width).
  function setButton(mode) {
    button.disabled = mode === "busy";
    button.setAttribute("aria-busy", String(mode === "busy"));
    button.replaceChildren(
      mode === "busy" ? el("span", { class: "spinner" }) : icon("tag", "icon-sm"),
      el("span", { text: tx("autotag.button") }),
    );
  }

  // Message below the bar: an error stays, a result disappears after a while.
  function setStatus(text, kind = "error") {
    clearTimeout(resultTimer);
    status.hidden = !text;
    status.className = `autotag-status is-${kind}`;
    status.replaceChildren(...(text ? [icon(kind === "ok" ? "check" : "alert", "icon-sm"), text] : []));
    if (text && kind === "ok") resultTimer = setTimeout(() => setStatus(""), AUTOTAG_RESULT_MS);
  }
  const setError = (text) => setStatus(text, "error");

  button.title = tx("autotag.title");
  setButton("idle");

  button.addEventListener("click", async () => {
    const body = getRequest();
    if (!body) return;
    if (body.error) { setError(body.error); return; }

    const mine = ++request;
    setButton("busy");
    setError("");
    try {
      const data = await api("/api/autotag", { method: "POST", body: JSON.stringify(body) });
      if (mine !== request) return;

      // Auto-tagging could have created new tags: refresh the tag list
      // so the picker and the rest of the app know them.
      const tags = data?.tags || [];
      if (tags.some((t) => !(tagStore.all || []).some((known) => known.id === t.id))) await loadTags(true);

      const current = picker.getSelectedTags();
      const added = tags.filter((t) => !current.some((c) => c.id === t.id));
      picker.setSelected([...current, ...added]);
      onApplied?.();
      setButton("idle");
      setStatus(tx("autotag.added", { n: added.length }), "ok");
    } catch (err) {
      if (mine !== request) return;
      setButton("idle");
      if (err.status !== 401) setError(autotagErrorText(err));
    }
  });

  return {
    // When switching to another clip: clear the message and forget the running request.
    reset() {
      request++;
      setButton("idle");
      setError("");
    },
  };
}
