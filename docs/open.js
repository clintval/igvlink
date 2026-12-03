"use strict";

function show(id) {
  document.getElementById(id).hidden = false;
}

// Keep the hash as written so encoded parameters survive; decode only a fully encoded link.
function linkFromHash(hash) {
  if (/^igv:/i.test(hash)) {
    return hash;
  }
  try {
    return decodeURIComponent(hash);
  } catch {
    return hash;
  }
}

function openLink() {
  for (const id of ["opening", "invalid", "about"]) {
    document.getElementById(id).hidden = true;
  }
  const given = linkFromHash(window.location.hash.slice(1));
  if (given === "") {
    show("about");
    return;
  }
  if (!/^igv:/i.test(given) || /[\u0000-\u001f\u007f]/.test(given)) {
    document.getElementById("given").textContent = given;
    show("invalid");
    show("about");
    return;
  }
  const link = document.getElementById("link");
  link.href = given;
  link.textContent = given;
  show("opening");
  watchForIgv();
  window.location.replace(given);
}

// Leave once IGV takes focus. A browser may ask before opening igvlink the first time, and
// leaving then would cancel it, so the first link waits until the browser regains focus.
function watchForIgv() {
  let firstTime = true;
  try {
    firstTime = localStorage.getItem("igvlink.opened") === null;
    localStorage.setItem("igvlink.opened", "1");
  } catch {
    // Storage may be blocked, in which case every link is treated as the first.
  }
  if (firstTime) {
    window.addEventListener("blur", () => {
      window.addEventListener("focus", leave, { once: true });
    }, { once: true });
    return;
  }
  const opened = Date.now();
  let timer;
  const check = () => {
    const elapsed = Date.now() - opened;
    if (elapsed > 120000) {
      clearInterval(timer);
    } else if (elapsed > 500 && !document.hasFocus()) {
      clearInterval(timer);
      window.removeEventListener("blur", check);
      leave();
    }
  };
  window.addEventListener("blur", check);
  timer = setInterval(check, 250);
}

// Close this tab if the browser allows it, or else go back to the page with the link.
function leave() {
  window.close();
  if (!window.closed && window.history.length > 1) {
    window.history.back();
  }
}

window.addEventListener("hashchange", openLink);
openLink();
