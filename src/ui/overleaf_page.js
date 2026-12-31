// Injected into the general-purpose browser tab. On an Overleaf project page
// it adds one import control; every other page is left untouched. The native
// side performs the import through Overleaf's Git integration, so this script
// only reports the project identity and never downloads or rewrites project
// files itself.
(function () {
  if (window.top !== window) return;
  if (window.__openlitOverleafBridge) return;
  window.__openlitOverleafBridge = true;

  function post(payload) {
    var text = JSON.stringify(payload);
    try {
      if (window.ipc && typeof window.ipc.postMessage === "function") {
        window.ipc.postMessage(text);
        return;
      }
    } catch (e) {}
    try {
      if (
        window.webkit &&
        window.webkit.messageHandlers &&
        window.webkit.messageHandlers.openliterature
      ) {
        window.webkit.messageHandlers.openliterature.postMessage(text);
      }
    } catch (e) {}
  }

  function overleafHost() {
    var host = (location.hostname || "").toLowerCase();
    return host === "overleaf.com" || /\.overleaf\.com$/.test(host);
  }

  function projectId() {
    var match = location.pathname.match(/\/project\/([A-Za-z0-9_-]+)/);
    if (match) return match[1];
    var meta = document.querySelector(
      'meta[name="ol-project_id"], meta[name="project_id"], meta[property="ol-project_id"]'
    );
    if (meta) {
      var content = (meta.getAttribute("content") || "").trim();
      if (/^[A-Za-z0-9_-]+$/.test(content)) return content;
    }
    return "";
  }

  function projectTitle() {
    var heading = document.querySelector(
      '.project-title, [data-testid="project-title"], [class*="project-title"]'
    );
    if (heading) {
      var text = (heading.textContent || "").trim();
      if (text) return text;
    }
    var title = (document.title || "").trim();
    return title
      .replace(/\s*[-–—|]\s*Overleaf.*$/i, "")
      .replace(/\s*[-–—|]\s*在线\s*LaTeX.*$/i, "")
      .trim();
  }

  function installStyle() {
    if (document.getElementById("openlit-overleaf-style")) return;
    var style = document.createElement("style");
    style.id = "openlit-overleaf-style";
    style.textContent =
      ".openlit-overleaf-actions{position:fixed;right:18px;bottom:18px;z-index:2147483000;display:flex;align-items:center;margin:0;}" +
      ".openlit-overleaf-import{appearance:none;border:1px solid #2f6fdd;background:#fff;color:#2f6fdd;border-radius:6px;padding:5px 11px;font-size:12px;line-height:18px;font-weight:600;font-family:inherit;cursor:pointer;white-space:nowrap;box-shadow:0 2px 10px rgba(15,23,42,.18);}" +
      ".openlit-overleaf-import:hover{background:#e7effc;}" +
      '.openlit-overleaf-import[data-state="pending"]{border-color:#9ca3af;color:#6b7280;background:#fff;cursor:default;}' +
      '.openlit-overleaf-import[data-state="done"]{border-color:#86efac;color:#15803d;background:#fff;cursor:default;}' +
      '.openlit-overleaf-import[data-state="error"]{border-color:#fca5a5;color:#b91c1c;background:#fff;}' +
      "@media (prefers-color-scheme: dark){.openlit-overleaf-import{background:#111827;border-color:#6ea8fe;color:#6ea8fe;}" +
      '.openlit-overleaf-import[data-state="pending"]{border-color:#4b5563;color:#9ca3af;background:#111827;}' +
      '.openlit-overleaf-import[data-state="done"]{border-color:#166534;color:#4ade80;background:#111827;}' +
      '.openlit-overleaf-import[data-state="error"]{border-color:#7f1d1d;color:#fca5a5;background:#111827;}}';
    (document.head || document.documentElement).appendChild(style);
  }

  function ensureButton() {
    if (!overleafHost() || !document.body) return;
    var id = projectId();
    if (!id) return;
    var actions = document.querySelector(".openlit-overleaf-actions");
    if (actions) {
      var old = actions.querySelector(".openlit-overleaf-import");
      if (old) {
        var current = actions.getAttribute("data-project-id") || "";
        if (current === id) return;
        actions.setAttribute("data-project-id", id);
        old.disabled = false;
        old.removeAttribute("data-state");
        old.textContent = "[导入OpenLiterature]";
        old.title = "导入到 OpenLiterature 论文库（不会覆盖任何本地或 Overleaf 文件）";
        return;
      }
      actions.remove();
    }
    actions = document.createElement("div");
    actions.className = "openlit-overleaf-actions notranslate";
    actions.setAttribute("data-project-id", id);
    var button = document.createElement("button");
    button.type = "button";
    button.className = "openlit-overleaf-import notranslate";
    button.textContent = "[导入OpenLiterature]";
    button.title = "导入到 OpenLiterature 论文库（不会覆盖任何本地或 Overleaf 文件）";
    button.addEventListener("click", function () {
      if (button.disabled) return;
      var project = projectId();
      if (!project) {
        button.textContent = "[未识别到项目]";
        return;
      }
      button.disabled = true;
      button.setAttribute("data-state", "pending");
      button.textContent = "[导入中…]";
      post({
        type: "overleafImport",
        projectId: project,
        projectUrl: location.href,
        title: projectTitle()
      });
    });
    actions.appendChild(button);
    document.body.appendChild(actions);
  }

  // The native import task calls this with the final state. It is also kept
  // safe against a navigation that removed the button.
  window.__openlitOverleafResult = function (ok, message) {
    var button = document.querySelector(".openlit-overleaf-import");
    if (!button) return;
    button.disabled = false;
    if (ok) {
      button.setAttribute("data-state", "done");
      button.textContent = "[已在论文库]";
    } else {
      button.setAttribute("data-state", "error");
      button.textContent = "[重试导入]";
    }
    button.title = message || "";
  };

  function boot() {
    if (!overleafHost()) return;
    installStyle();
    ensureButton();
  }

  function observe() {
    if (!overleafHost() || !document.body) return;
    var observer = new MutationObserver(function () {
      if (!document.querySelector(".openlit-overleaf-actions")) ensureButton();
    });
    observer.observe(document.body, { childList: true, subtree: true });
    setInterval(boot, 1500);
  }

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", boot);
  } else {
    boot();
  }
  document.addEventListener("DOMContentLoaded", observe);
  window.addEventListener("popstate", boot);
  window.addEventListener("hashchange", boot);
  window.addEventListener("pageshow", boot);
})();
