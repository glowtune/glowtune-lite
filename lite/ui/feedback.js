// Settings › Feedback: sends a message to our inbox through Web3Forms, the
// same way the full Glowtune does. It goes from this window (Web3Forms takes
// messages from a browser only), so it costs nothing once Settings is closed.
// Offline: the message waits here and goes out the next time Settings opens
// online. At most SEND_LIMIT messages an hour.
(() => {
  // Made to be public: it can only send email to us.
  const ACCESS_KEY = "9abbe5f9-7455-4dbf-990e-e809e037006e";
  const ENDPOINT = "https://api.web3forms.com/submit";
  const SEND_LIMIT = 3, HOUR = 3600000, BODY_MIN = 10, BODY_MAX = 5000;
  const SENT = "glowtune.feedback.sent", QUEUE = "glowtune.feedback.queue", NAME = "glowtune.feedback.name";
  const KINDS = [["bug", "Something's broken", "Bug"], ["complaint", "Didn't like it", "Complaint"], ["idea", "Feature idea", "Idea"], ["review", "I like it", "Review"], ["other", "Other", "Other"]];
  const AREAS = ["Lyrics", "Wallpaper", "Clock", "Glow", "Album art card", "My colours", "Screens", "Shortcuts", "Other"];
  const HINTS = {
    bug: "What happened, and what were you doing? Which song or app was playing?",
    idea: "What would you like Glowtune Lite to do?",
    review: "What do you like? What would make it better?",
  };

  const $ = id => document.getElementById(id);
  let kind = "bug", rating = 0, info = [], busy = false, flushing = false;

  // ── Kept in this window ── failures are fine.
  function read(key, fallback) {
    try {
      const raw = localStorage.getItem(key);
      return raw ? JSON.parse(raw) : fallback;
    } catch { return fallback; }
  }
  function write(key, value) {
    try { localStorage.setItem(key, JSON.stringify(value)); } catch { /* nothing to keep */ }
  }
  const sentTimes = () => read(SENT, []).filter(t => Date.now() - t < HOUR);

  // ── The message ──
  function draft() {
    return {
      kind, rating,
      area: $("fbArea").value,
      title: $("fbTitle").value.trim(),
      body: $("fbBody").value.trim(),
      name: $("fbName").value.trim(),
      email: $("fbEmail").value.trim(),
      publish: kind === "review" && $("fbPublish").checked,
      info: $("fbWithInfo").checked ? info : [],
    };
  }
  function problem(d) {
    if (!d.name) return "Put your name, or any nickname.";
    if (!d.title) return "Give it a short title.";
    if (d.body.length < BODY_MIN) return "Tell a little more in the message.";
    if (d.body.length > BODY_MAX) return `Keep the message under ${BODY_MAX} characters.`;
    if (d.email && !/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(d.email)) return "That email doesn't look right. Leave it empty if you don't want a reply.";
    return null;
  }
  function payload(d) {
    const head = [`From: ${d.name}`];
    if (d.kind === "review") {
      if (d.rating > 0) head.push(`Rating: ${"★".repeat(d.rating)}${"☆".repeat(5 - d.rating)} (${d.rating}/5)`);
      head.push(`OK to publish on the website: ${d.publish ? "yes" : "no"}`);
    }
    const parts = [head.join("\n"), d.body];
    if (d.info.length) parts.push("— App info —\n" + d.info.map(l => `${l.name}: ${l.value}`).join("\n"));
    const tag = KINDS.find(k => k[0] === d.kind)[2];
    const out = {
      access_key: ACCESS_KEY,
      subject: `[Glowtune Lite][${tag}][${d.area}] ${d.title}`,
      from_name: `${d.name} via Glowtune Lite`,
      name: d.name,
      message: parts.join("\n\n"),
    };
    if (d.email) out.email = d.email; // becomes the reply-to address
    return out;
  }

  // ── Sending ──
  async function post(message) {
    const res = await fetch(ENDPOINT, {
      method: "POST",
      headers: { "Content-Type": "application/json", Accept: "application/json" },
      body: JSON.stringify(message),
    });
    let why = "";
    try { why = (await res.json()).message ?? ""; } catch { /* not JSON */ }
    return { ok: res.ok, why };
  }
  /** "sent", or "queued" when there is no way out; throws when refused. */
  async function send(d) {
    const message = payload(d);
    write(SENT, [...sentTimes(), Date.now()]);
    let result;
    try {
      if (!navigator.onLine) throw new Error("offline");
      result = await post(message);
    } catch {
      write(QUEUE, [...read(QUEUE, []), message]);
      return "queued";
    }
    if (!result.ok) throw new Error(result.why || "The message couldn't be sent. Try again later.");
    return "sent";
  }
  /** Sends what waited while offline. */
  async function flush() {
    const waiting = read(QUEUE, []);
    if (flushing || !waiting.length || !navigator.onLine) return;
    flushing = true;
    let sent = 0;
    const left = [];
    for (const message of waiting) {
      try {
        // Refused is not a network problem: sending it again won't help.
        if ((await post(message)).ok) sent++;
      } catch { left.push(message); }
    }
    // Anything written meanwhile stays in the queue.
    write(QUEUE, [...left, ...read(QUEUE, []).slice(waiting.length)]);
    flushing = false;
    if (sent) say(sent === 1 ? "Your earlier message was sent." : `Your ${sent} earlier messages were sent.`);
  }

  // ── The form ──
  function say(text, warn = false) {
    const note = $("fbNote");
    note.textContent = text;
    note.classList.toggle("error", warn);
  }
  function showKind() {
    for (const b of $("fbKinds").children) b.setAttribute("aria-pressed", b.dataset.v === kind);
    for (const el of document.querySelectorAll("[data-review]")) el.classList.toggle("hidden", kind !== "review");
    $("fbBody").placeholder = HINTS[kind] || "Tell us what's on your mind.";
  }
  function showStars() {
    for (const b of $("fbStars").children) {
      const n = Number(b.dataset.v);
      b.classList.toggle("on", rating >= n);
      b.setAttribute("aria-pressed", rating === n);
    }
  }
  function button(value, text, click) {
    const b = document.createElement("button");
    b.type = "button";
    b.dataset.v = value;
    b.textContent = text;
    b.addEventListener("click", click);
    return b;
  }

  for (const [value, text] of KINDS) $("fbKinds").append(button(value, text, () => { kind = value; showKind(); }));
  for (let n = 1; n <= 5; n++) {
    const star = button(n, "★", () => { rating = n; showStars(); });
    star.setAttribute("aria-label", `${n} of 5`);
    $("fbStars").append(star);
  }
  for (const area of AREAS) $("fbArea").append(new Option(area));
  $("fbName").value = read(NAME, "");
  showKind();
  showStars();

  $("fbShowInfo").addEventListener("click", () => {
    const hidden = $("fbInfo").classList.toggle("hidden");
    $("fbShowInfo").textContent = hidden ? "See what's sent" : "Hide";
    $("fbShowInfo").setAttribute("aria-expanded", !hidden);
  });
  $("fbWithInfo").addEventListener("change", () => $("fbLines").classList.toggle("off", !$("fbWithInfo").checked));
  $("fbBody").addEventListener("input", () => {
    const n = $("fbBody").value.trim().length;
    $("fbMore").classList.toggle("hidden", n === 0 || n >= BODY_MIN);
  });

  $("fbForm").addEventListener("submit", async event => {
    event.preventDefault();
    if (busy) return;
    const d = draft();
    const why = problem(d);
    if (why) return say(why, true);
    if (sentTimes().length >= SEND_LIMIT) return say("That's a few messages this hour. Try again a little later.", true);
    busy = true;
    $("fbSend").disabled = true;
    $("fbSend").textContent = "Sending…";
    say("");
    try {
      const done = await send(d);
      write(NAME, d.name);
      $("fbThanksTitle").textContent = done === "sent" ? "Thanks! We got your message." : "Saved. It'll be sent when you're back online.";
      $("fbReply").textContent = d.email ? `If there's a reply, it goes to ${d.email}.` : "Leave an email next time if you'd like a reply.";
      $("fbForm").classList.add("hidden");
      $("fbThanks").classList.remove("hidden");
    } catch (error) {
      say(error.message || String(error), true);
    } finally {
      busy = false;
      $("fbSend").disabled = false;
      $("fbSend").textContent = "Send feedback";
    }
  });
  $("fbAgain").addEventListener("click", () => {
    for (const id of ["fbTitle", "fbBody"]) $(id).value = "";
    $("fbPublish").checked = false;
    rating = 0;
    showStars();
    say("");
    $("fbThanks").classList.add("hidden");
    $("fbForm").classList.remove("hidden");
  });

  window.addEventListener("online", flush);
  flush();

  /** Called by the page each time Feedback opens. */
  window.feedbackInfo = lines => {
    info = Array.isArray(lines) ? lines : [];
    $("fbLines").replaceChildren(...info.flatMap(line => [["dt", line.name], ["dd", line.value]].map(([tag, text]) => {
      const el = document.createElement(tag);
      el.textContent = text;
      return el;
    })));
  };
})();
