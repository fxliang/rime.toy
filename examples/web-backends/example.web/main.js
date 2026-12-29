"use strict";
const panel = document.getElementById("panel");
const candidates = document.getElementById("candidates");
let update;
let lastSize = "";
function resize() {
  if (!update) return;
  const box = document.body.getBoundingClientRect();
  const key = `${update.model.revision}:${Math.ceil(box.width)}:${Math.ceil(box.height)}`;
  if (key !== lastSize) {
    lastSize = key;
    update.resize(box.width, box.height);
  }
}
new ResizeObserver(resize).observe(document.body);
rimeToy.onUpdate(snapshot => {
  update = snapshot;
  const { model, settings, dark, environment } = snapshot;
  document.documentElement.classList.toggle("dark", dark);
  document.documentElement.style.setProperty("--font-size", `${settings.font_size}px`);
  if (CSS.supports("color", settings.accent)) document.documentElement.style.setProperty("--accent", settings.accent);
  if (environment) {
    document.documentElement.style.setProperty("--work-width", `${Math.min(800, environment.work_area.width / environment.scale)}px`);
    document.documentElement.style.setProperty("--panel-height", `${Math.max(1, environment.work_area.height / environment.scale - 24)}px`);
  }
  document.getElementById("preedit").textContent = model.context.preedit.value;
  document.getElementById("auxiliary").textContent = model.context.auxiliary.value;
  candidates.replaceChildren(...model.context.candidates.map((candidate, index) => {
    const button = document.createElement("button");
    button.classList.toggle("selected", index === model.context.highlighted);
    for (const [name, value] of [["label", candidate.label], ["text", candidate.text], ["comment", candidate.comment]]) {
      const span = document.createElement("span");
      span.className = name;
      span.textContent = value;
      button.append(span);
    }
    button.onclick = () => snapshot.select(index);
    return button;
  }));
  document.getElementById("paging").hidden = !model.context.candidates.length;
  document.getElementById("page").textContent = `${model.context.page + 1}`;
  document.getElementById("previous").onclick = () => snapshot.page(false);
  document.getElementById("next").onclick = () => snapshot.page(true);
  document.getElementById("previous").disabled = model.context.page === 0;
  document.getElementById("next").disabled = model.context.total_pages > 0 && model.context.page + 1 >= model.context.total_pages;
  requestAnimationFrame(resize);
});
panel.addEventListener("wheel", event => {
  if (panel.scrollHeight > panel.clientHeight) return;
  if (event.deltaY && update) update.page(event.deltaY > 0);
  event.preventDefault();
}, { passive: false });
