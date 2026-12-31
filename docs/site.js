const body = document.body, agent = navigator.userAgent;
const phone = /Android|iPhone|iPad|Mobile/.test(agent) || (/Mac/.test(agent) && navigator.maxTouchPoints > 1);

/** Shows the button and the steps for this system. */
function choose(os) {
  body.dataset.os = os;
  document.querySelectorAll("button[data-choose]").forEach((b) => b.setAttribute("aria-pressed", b.dataset.choose === os));
}
document.querySelectorAll("[data-choose]").forEach((b) => (b.onclick = (e) => {
  if (b.tagName === "BUTTON") e.preventDefault();
  choose(b.dataset.choose);
}));
document.querySelector(".os").hidden = false;
document.querySelector(".phone").hidden = !phone;
choose(/Windows/.test(agent) ? "win" : "mac");

const compare = document.querySelector(".compare");
compare.querySelector("input").oninput = (e) => compare.style.setProperty("--at", `${e.target.value}%`);

document.querySelectorAll(".code button").forEach((b) => {
  const name = b.textContent;
  b.onclick = async () => {
    await navigator.clipboard.writeText(b.previousElementSibling.textContent.trim());
    b.textContent = b.dataset.done;
    setTimeout(() => (b.textContent = name), 1600);
  };
});
