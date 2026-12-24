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

  // The host calls this after an import settles so the row can show the result.
  window.__openlitImportResult = function (id, ok, message) {
    var buttons = document.querySelectorAll(".openlit-import");
    for (var i = 0; i < buttons.length; i++) {
      var button = buttons[i];
      if (button.getAttribute("data-paper-id") !== id) continue;
      if (ok) {
        button.setAttribute("data-state", "done");
        button.textContent = "[已入库]";
        button.title = message || "已导入到 OpenLiterature";
      } else {
        button.removeAttribute("data-state");
        button.textContent = "[重试导入]";
        button.title = message || "导入失败，点击重试";
      }
    }
  };

  var openExternal = function (url) {
    post({ type: "openExternal", url: url });
  };

  // Keep papers.cool navigation inside the page and hand every other site to
  // the system browser. The site marks most links as _blank.
  document.addEventListener(
    "click",
    function (event) {
      var anchor =
        event.target && event.target.closest
          ? event.target.closest("a[href]")
          : null;
      if (!anchor) return;
      if (anchor.classList && anchor.classList.contains("openlit-import")) return;
      var raw = anchor.getAttribute("href");
      if (!raw || raw.charAt(0) === "#") return;
      if (raw.toLowerCase().indexOf("javascript:") === 0) return;
      var url;
      try {
        url = new URL(anchor.href, location.href);
      } catch (e) {
        return;
      }
      if (url.protocol !== "http:" && url.protocol !== "https:") return;
      if (url.origin === location.origin) {
        if (anchor.target === "_blank") {
          event.preventDefault();
          location.assign(url.href);
        }
        return;
      }
      event.preventDefault();
      event.stopPropagation();
      openExternal(url.href);
    },
    true
  );

  // cool.js opens search, sort and related-paper links through window.open.
  window.open = function (url) {
    if (!url) return null;
    var resolved;
    try {
      resolved = new URL(url, location.href);
    } catch (e) {
      return null;
    }
    if (resolved.origin === location.origin) {
      location.assign(resolved.href);
    } else {
      openExternal(resolved.href);
    }
    return null;
  };

  // WebView2 runs the injected script before the document element exists, so
  // the branch and the stylesheet are read only once the DOM is ready.
  var branch = "";
  var pageBranch = function () {
    if (!branch) branch = (document.body && document.body.id) || "";
    return branch;
  };

  var installStyle = function () {
    var root = document.head || document.documentElement;
    if (!root) return;
    var style = document.createElement("style");
    style.textContent =
      ".openlit-import{color:#0a7a5a;cursor:pointer;margin:0 4px;font-weight:600;white-space:nowrap;}" +
      ".openlit-import:hover{text-decoration:underline;}" +
      '.openlit-import[data-state="pending"]{color:#999;cursor:default;text-decoration:none;}' +
      '.openlit-import[data-state="done"]{color:#888;cursor:default;text-decoration:none;}';
    root.appendChild(style);
  };

  var decorate = function (panel) {
    if (!panel || panel.querySelector(".openlit-import")) return;
    var branch = pageBranch();
    if (branch !== "arxiv" && branch !== "venue") return;
    var title = panel.querySelector("h2.title");
    if (!title) return;
    var titleLink = panel.querySelector('a[id^="title-"]');
    if (!titleLink) return;
    var upstream = title.querySelector("a[href]");
    var button = document.createElement("a");
    button.className = "openlit-import notranslate";
    button.textContent = "[导入OpenLiterature]";
    button.title = "导入到 OpenLiterature";
    button.setAttribute("data-paper-id", panel.id);
    button.setAttribute("data-branch", branch);
    button.setAttribute("data-url", upstream ? upstream.href : "");
    titleLink.insertAdjacentElement("afterend", button);
    titleLink.insertAdjacentText("afterend", " ");
  };

  var decorateAll = function (root) {
    var panels = (root || document).querySelectorAll(".panel.paper");
    for (var i = 0; i < panels.length; i++) decorate(panels[i]);
  };

  var scheduled = false;
  var schedule = function () {
    if (scheduled) return;
    scheduled = true;
    window.requestAnimationFrame(function () {
      scheduled = false;
      decorateAll(document);
    });
  };

  var start = function () {
    installStyle();
    decorateAll(document);
    var papers = document.querySelector(".papers");
    if (papers && window.MutationObserver) {
      new MutationObserver(schedule).observe(papers, {
        childList: true,
        subtree: true,
      });
    }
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
          ? event.target.closest(".openlit-import")
          : null;
      if (!button) return;
      event.preventDefault();
      event.stopPropagation();
      if (button.getAttribute("data-state")) return;
      button.setAttribute("data-state", "pending");
      button.textContent = "[导入中…]";
      var id = button.getAttribute("data-paper-id");
      var titleLink = document.getElementById("title-" + id);
      post({
        type: "import",
        id: id,
        branch: button.getAttribute("data-branch"),
        url: button.getAttribute("data-url"),
        title: titleLink ? titleLink.textContent.trim() : null,
      });
    },
    true
  );
})();
