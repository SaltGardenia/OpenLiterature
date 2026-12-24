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

  var linkIndex = {};
  var safeLink = function (value) {
    if (typeof value !== "string") return "";
    value = value.trim();
    return /^https?:\/\//i.test(value) ? value : "";
  };

  // Hugging Face renders the daily/trending rows into the DailyPapers
  // component's data-props. It is the only place the card markup exposes the
  // repo and project links, so keep an id -> links index for import clicks.
  var indexLinks = function () {
    var node = document.querySelector('[data-target="DailyPapers"]');
    if (!node) return;
    var raw = node.getAttribute("data-props");
    if (!raw) return;
    if (raw.indexOf("&quot;") !== -1) {
      raw = raw.replace(/&quot;/g, '"').replace(/&amp;/g, "&");
    }
    var props;
    try {
      props = JSON.parse(raw);
    } catch (e) {
      return;
    }
    var rows = props.dailyPapers || [];
    for (var i = 0; i < rows.length; i++) {
      var paper = rows[i] && rows[i].paper ? rows[i].paper : rows[i];
      if (!paper || !paper.id) continue;
      linkIndex[paper.id] = {
        codeUrl: safeLink(paper.githubRepo),
        projectUrl: safeLink(paper.projectPage),
      };
    }
  };

  var articleCodeUrl = function (article) {
    if (!article) return "";
    var links = article.querySelectorAll('a[href*="github.com/"]');
    for (var i = 0; i < links.length; i++) {
      var url = safeLink(links[i].getAttribute("href"));
      if (url) return url;
    }
    return "";
  };

  // WebView2 runs the injected script before the document element exists, so
  // the stylesheet is installed only once the DOM is ready.
  var installStyle = function () {
    var root = document.head || document.documentElement;
    if (!root) return;
    var style = document.createElement("style");
    style.textContent =
      ".openlit-hf-actions{margin:-4px 0 8px;display:flex;align-items:center;gap:8px;}" +
      ".openlit-hf-actions .openlit-import{appearance:none;border:1px solid #f59e0b;background:transparent;color:#b45309;border-radius:6px;padding:2px 8px;font-size:12px;line-height:18px;font-weight:600;cursor:pointer;white-space:nowrap;font-family:inherit;}" +
      ".openlit-hf-actions .openlit-import:hover{background:#fef3c7;}" +
      '.openlit-hf-actions .openlit-import[data-state="pending"]{border-color:#9ca3af;color:#6b7280;cursor:default;background:transparent;}' +
      '.openlit-hf-actions .openlit-import[data-state="done"]{border-color:#86efac;color:#15803d;cursor:default;background:transparent;}' +
      "@media (prefers-color-scheme: dark){.openlit-hf-actions .openlit-import{color:#fbbf24;border-color:#b45309;}.openlit-hf-actions .openlit-import:hover{background:#422006;}.openlit-hf-actions .openlit-import[data-state=done]{color:#4ade80;border-color:#166534;}}";
    root.appendChild(style);
  };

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
    if (!article) return;
    // The trending layout renders a desktop and a mobile title, one of which is
    // hidden by CSS. Decorate every heading so the visible variant always has a
    // button, even after a responsive layout switch.
    var headings = article.querySelectorAll("h3");
    for (var h = 0; h < headings.length; h++) {
      var heading = headings[h];
      var next = heading.nextElementSibling;
      if (next && next.classList && next.classList.contains("openlit-hf-actions")) {
        continue;
      }
      var titleLink = null;
      var id = null;
      var links = heading.querySelectorAll("a[href]");
      for (var i = 0; i < links.length; i++) {
        id = paperId(links[i].getAttribute("href"));
        if (id) {
          titleLink = links[i];
          break;
        }
      }
      if (!titleLink || !id) continue;

      var actions = document.createElement("div");
      actions.className = "openlit-hf-actions";
      var button = document.createElement("button");
      button.type = "button";
      button.className = "openlit-import notranslate";
      button.textContent = "[导入OpenLiterature]";
      button.title = "导入到 OpenLiterature";
      button.setAttribute("data-paper-id", id);
      button.setAttribute("data-url", "https://arxiv.org/abs/" + id);
      actions.appendChild(button);
      heading.insertAdjacentElement("afterend", actions);
    }
  };

  var decorateAll = function () {
    var articles = document.querySelectorAll("article");
    for (var i = 0; i < articles.length; i++) decorate(articles[i]);
  };

  var lastHref = location.href;
  var scheduled = false;
  var schedule = function () {
    if (scheduled) return;
    scheduled = true;
    window.requestAnimationFrame(function () {
      scheduled = false;
      if (location.href !== lastHref) {
        lastHref = location.href;
        indexLinks();
      }
      decorateAll();
    });
  };

  var start = function () {
    installStyle();
    indexLinks();
    decorateAll();
    if (window.MutationObserver) {
      new MutationObserver(schedule).observe(document.documentElement, {
        childList: true,
        subtree: true,
      });
    }
    // Nuxt hydrates after the document-end script, replacing the server-rendered
    // cards. Re-decorate for a while after load so a slow hydration still gets
    // buttons, including after a paperswithcode.com redirect.
    var attempts = 0;
    var retry = function () {
      indexLinks();
      decorateAll();
      attempts += 1;
      if (attempts < 15) window.setTimeout(retry, 1500);
    };
    window.setTimeout(retry, 500);
    window.addEventListener("load", retry);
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
      var id = button.getAttribute("data-paper-id");
      var links = linkIndex[id] || {};
      post({
        type: "import",
        id: id,
        branch: "arxiv",
        url: button.getAttribute("data-url"),
        title: null,
        codeUrl: links.codeUrl || articleCodeUrl(button.closest("article")),
        projectUrl: links.projectUrl || "",
      });
    },
    true
  );
})();
