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
  window.location.replace(given);
}

window.addEventListener("hashchange", openLink);
openLink();
