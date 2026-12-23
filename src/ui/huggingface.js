(function () {
  "use strict";

  if (window.top !== window) return;

  var post = function (message) {
    try {
      var text = JSON.stringify(message);
      if (window.ipc && typeof window.ipc.postMessage === "function") {
        window.ipc.postMessage(text);
      } else if (
        window.webkit &&
        window.webkit.messageHandlers &&
        window.webkit.messageHandlers.openliterature
      ) {
        window.webkit.messageHandlers.openliterature.postMessage(text);
      }
    } catch (e) {}
  };

  window.__openlitImportResult = function (id, ok, message) {
    var buttons = document.querySelectorAll(".openlit-import");
    for (var i = 0; i < buttons.length; i++) {
      var button = buttons[i];
      if (button.getAttribute("data-paper-id") !== id) continue;
      if (ok) {
        button.setAttribute("data-state", "done");
        button.textContent = "[已入库]";
        button.disabled = true;
        button.title = message || "已导入到 OpenLiterature";
      } else {
        button.removeAttribute("data-state");
        button.textContent = "[重试导入]";
        button.disabled = false;
        button.title = message || "导入失败，点击重试";
      }
    }
  };

  var style = document.createElement("style");
  style.textContent =
    ".openlit-hf-actions{margin:-4px 0 8px;display:flex;align-items:center;gap:8px;}" +
    ".openlit-hf-actions .openlit-import{appearance:none;border:1px solid #f59e0b;background:transparent;color:#b45309;border-radius:6px;padding:2px 8px;font-size:12px;line-height:18px;font-weight:600;cursor:pointer;white-space:nowrap;font-family:inherit;}" +
    ".openlit-hf-actions .openlit-import:hover{background:#fef3c7;}" +
    '.openlit-hf-actions .openlit-import[data-state="pending"]{border-color:#9ca3af;color:#6b7280;cursor:default;background:transparent;}' +
    '.openlit-hf-actions .openlit-import[data-state="done"]{border-color:#86efac;color:#15803d;cursor:default;background:transparent;}' +
    "@media (prefers-color-scheme: dark){.openlit-hf-actions .openlit-import{color:#fbbf24;border-color:#b45309;}.openlit-hf-actions .openlit-import:hover{background:#422006;}.openlit-hf-actions .openlit-import[data-state=done]{color:#4ade80;border-color:#166534;}}";
  (document.head || document.documentElement).appendChild(style);

  var paperId = function (href) {
    var path;
    try {
      path = new URL(href, location.href).pathname;
    } catch (e) {
      return null;
    }
    var match = path.match(/^\/papers\/([0-9]{4}\.[0-9]{4,5})\/?$/);
    return match ? match[1] : null;
  };

  var decorate = function (article) {
    if (!article || article.querySelector(".openlit-hf-actions")) return;
    var titleLink = null;
    var id = null;
    var links = article.querySelectorAll("h3 a[href]");
    for (var i = 0; i < links.length; i++) {
      id = paperId(links[i].getAttribute("href"));
      if (id) {
        titleLink = links[i];
        break;
      }
    }
    if (!titleLink || !id) return;

    var actions = document.createElement("div");
    actions.className = "openlit-hf-actions";
    var button = document.createElement("button");
    button.type = "button";
    button.className = "openlit-import notranslate";
    button.textContent = "[导入]";
    button.title = "导入到 OpenLiterature";
    button.setAttribute("data-paper-id", id);
    button.setAttribute("data-url", "https://arxiv.org/abs/" + id);
    actions.appendChild(button);
    var heading = titleLink.closest("h3");
    if (!heading) return;
    heading.insertAdjacentElement("afterend", actions);
  };

  var decorateAll = function () {
    var articles = document.querySelectorAll("article");
    for (var i = 0; i < articles.length; i++) decorate(articles[i]);
  };

  var scheduled = false;
  var schedule = function () {
    if (scheduled) return;
    scheduled = true;
    window.requestAnimationFrame(function () {
      scheduled = false;
      decorateAll();
    });
  };

  var start = function () {
    decorateAll();
    if (window.MutationObserver) {
      new MutationObserver(schedule).observe(document.body, {
        childList: true,
        subtree: true,
      });
    }
    // Nuxt hydrates after the document-end script, replacing the server-rendered
    // cards. Re-decorate after hydration settles.
    window.setTimeout(decorateAll, 500);
    window.setTimeout(decorateAll, 1500);
    window.setTimeout(decorateAll, 3000);
  };

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", start, { once: true });
  } else {
    start();
  }
  window.addEventListener("pageshow", schedule);

  document.addEventListener(
    "click",
    function (event) {
      var button =
        event.target && event.target.closest
          ? event.target.closest(".openlit-hf-actions .openlit-import")
          : null;
      if (!button) return;
      event.preventDefault();
      event.stopPropagation();
      if (button.getAttribute("data-state")) return;
      button.setAttribute("data-state", "pending");
      button.textContent = "[导入中…]";
      button.disabled = true;
      post({
        type: "import",
        id: button.getAttribute("data-paper-id"),
        branch: "arxiv",
        url: button.getAttribute("data-url"),
        title: null,
      });
    },
    true
  );
})();
