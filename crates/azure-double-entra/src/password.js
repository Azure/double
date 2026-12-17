const find = (selector) => document.querySelector(selector);
const heading = find("h1");
const summary = find("summary");
const details = find("details");
const accounts = find("#accounts");
const username = find("#username");
const password = find("#password");
const show = find("#show");
const back = find("#back");
let selected;

function reveal(visible) {
  password.type = visible ? "text" : "password";
  show.textContent = visible ? "Hide" : "Show";
}

function clearEntry() {
  password.value = "";
  reveal(false);
}

function choose(open, focus) {
  clearEntry();
  selected = null;
  username.value = "";
  username.readOnly = false;
  details.open = open;
  summary.hidden = false;
  if (accounts) {
    accounts.hidden = false;
    find("#helper").textContent = open
      ? "Select an account or enter a test user name below."
      : "Select an account to sign in immediately.";
  }
  for (const row of document.querySelectorAll(".account")) {
    row.type = open ? "button" : "submit";
    row.ariaLabel = `${open ? "Select" : "Sign in as"} ${row.lastElementChild.innerText}`;
  }
  heading.textContent = open ? (accounts ? "Choose an account for password" : "Enter password") : "Pick an account";
  focus.focus();
}

summary.onclick = (event) => {
  event.preventDefault();
  choose(!details.open, details.open ? summary : heading);
};
for (const row of document.querySelectorAll(".account")) {
  row.onclick = () => {
    if (!details.open) return;
    clearEntry();
    selected = row;
    username.value = row.dataset.login;
    username.readOnly = true;
    accounts.hidden = summary.hidden = true;
    find("#helper").textContent = row.value;
    heading.textContent = "Enter password";
    heading.focus();
  };
}
show.hidden = back.hidden = false;
show.onclick = () => reveal(password.type === "password");
back.onclick = () => choose(Boolean(selected), selected ?? summary);
addEventListener("pagehide", clearEntry);
