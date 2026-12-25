(function () {
  "use strict";

  if (window.top !== window) return;

  var host = location.hostname;
  var site = "";
  if (host.indexOf("scholar.google.") === 0) site = "scholar";
  else if (host.indexOf("scopus.com") === 0 || host.slice(-11) === ".scopus.com") site = "scopus";
  else if (host === "openaccess.thecvf.com") site = "cvf";
  else if (host === "arxiv.org" || host === "www.arxiv.org") site = "arxiv";
  if (!site) return;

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
    var buttons = document.querySelectorAll(".openlit-web-import");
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

  var entries = {};

  var clean = function (value) {
    if (value === null || value === undefined) return "";
    return String(value).replace(/\s+/g, " ").trim();
  };

  var absolute = function (value) {
    if (typeof value !== "string" || !value.trim()) return "";
    try {
      var url = new URL(value, location.href);
      return url.protocol === "http:" || url.protocol === "https:" ? url.href : "";
    } catch (e) {
      return "";
    }
  };

  var doiFrom = function (value) {
    var match = clean(value).match(/10\.\d{4,9}\/[^\s"<>]+/);
    return match ? match[0].replace(/[.,;)\]}'"]+$/, "") : "";
  };

  var arxivIdFrom = function (value) {
    if (!value) return "";
    try {
      var url = new URL(value, location.href);
      var match = url.pathname.match(/^\/(?:abs|pdf)\/(.+)$/i);
      if (!match) return "";
      return decodeURIComponent(match[1])
        .replace(/\.pdf$/i, "")
        .replace(/\/+$/, "")
        .replace(/v\d+$/i, "");
    } catch (e) {
      return "";
    }
  };

  var uniqueId = function (prefix, value) {
    var hash = 5381;
    var text = String(value || prefix);
    for (var i = 0; i < text.length; i++) {
      hash = (hash * 33) ^ text.charCodeAt(i);
    }
    return prefix + "-" + (hash >>> 0).toString(36);
  };

  var installStyle = function () {
    var root = document.head || document.documentElement;
    if (!root) return;
    var style = document.createElement("style");
    style.textContent =
      ".openlit-web-actions{display:inline-flex;align-items:center;margin-left:8px;vertical-align:middle;}" +
      ".openlit-web-import{appearance:none;border:1px solid #2f6fdd;background:transparent;color:#2f6fdd;border-radius:5px;padding:1px 7px;font-size:12px;line-height:18px;font-weight:600;font-family:inherit;cursor:pointer;white-space:nowrap;}" +
      ".openlit-web-import:hover{background:#e7effc;}" +
      '.openlit-web-import[data-state="pending"]{border-color:#9ca3af;color:#6b7280;background:transparent;cursor:default;}' +
      '.openlit-web-import[data-state="done"]{border-color:#86efac;color:#15803d;background:transparent;cursor:default;}' +
      "@media (prefers-color-scheme: dark){.openlit-web-import{border-color:#6ea8fe;color:#6ea8fe;}.openlit-web-import:hover{background:#1c2c42;}.openlit-web-import[data-state=done]{color:#4ade80;border-color:#166534;}}";
    root.appendChild(style);
  };

  var addButton = function (anchor, meta) {
    if (!anchor || !anchor.parentNode) return;
    var next = anchor.nextElementSibling;
    if (next && next.classList && next.classList.contains("openlit-web-actions")) {
      return;
    }
    var id = meta.id || uniqueId(site, meta.url || meta.title);
    meta.id = id;
    entries[id] = meta;

    var actions = document.createElement("span");
    actions.className = "openlit-web-actions notranslate";
    var button = document.createElement("button");
    button.type = "button";
    button.className = "openlit-web-import notranslate";
    button.textContent = "[导入OpenLiterature]";
    button.title = "导入到 OpenLiterature";
    button.setAttribute("data-paper-id", id);
    actions.appendChild(button);
    anchor.insertAdjacentElement("afterend", actions);
  };

  var stripTitlePrefix = function (value) {
    return clean(value).replace(/^\[(?:PDF|HTML|BOOK|CITATION|B|M)\]\s*/i, "");
  };

  var scholar = function () {
    var rows = document.querySelectorAll(".gs_r");
    for (var i = 0; i < rows.length; i++) {
      var row = rows[i];
      var titleLink =
        row.querySelector(".gs_ri h3.gs_rt a[href]") ||
        row.querySelector("h3.gs_rt a[href]");
      if (!titleLink) continue;
      var title = stripTitlePrefix(titleLink.textContent);
      if (!title) continue;

      var metaLine = row.querySelector(".gs_a");
      var metaText = clean(metaLine ? metaLine.textContent : "");
      var parts = metaText.split(" - ");
      var authors = [];
      if (parts[0]) {
        var rawAuthors = parts[0].split(",");
        for (var a = 0; a < rawAuthors.length; a++) {
          var name = clean(rawAuthors[a]).replace(/^…\s*/, "");
          if (name) authors.push(name);
        }
      }
      var yearMatch = metaText.match(/\b(?:19|20)\d{2}\b/);
      var year = yearMatch ? yearMatch[0] : "";
      var publication = "";
      if (parts.length > 1) {
        publication = clean(parts.slice(1).join(" - "))
          .replace(/,?\s*(?:19|20)\d{2}\b.*$/, "")
          .replace(/^[,\s-]+|[,\s-]+$/g, "");
      }
      var pdfLink =
        row.querySelector(".gs_ggs a[href]") ||
        row.querySelector(".gs_or_ggsm a[href]") ||
        row.querySelector("a[href$='.pdf']");
      var url = absolute(titleLink.getAttribute("href"));
      var pdfUrl = pdfLink ? absolute(pdfLink.getAttribute("href")) : "";
      if (!pdfUrl && /\.pdf(?:[?#]|$)/i.test(url)) pdfUrl = url;
      var rowText = clean(row.textContent);
      var id = row.getAttribute("data-cid");
      addButton(titleLink, {
        id: id ? "gs-" + id : "",
        url: url,
        pdfUrl: pdfUrl,
        doi: doiFrom(rowText),
        title: title,
        authors: authors,
        publication: publication,
        year: year,
        abstract: "",
      });
    }
  };

  var scopusAuthors = function (card) {
    if (!card) return [];
    var names = [];
    var nodes = card.querySelectorAll(
      'a[href*="authorId"], a[href*="authid"], a[href*="/author/"], [data-testid*="author"]',
    );
    for (var i = 0; i < nodes.length; i++) {
      var name = clean(nodes[i].textContent);
      if (!name || name.length > 80) continue;
      if (!/^authors?$/i.test(name) && names.indexOf(name) === -1) names.push(name);
    }
    return names;
  };

  var scopus = function () {
    var links = document.querySelectorAll(
      'a[href*="/record/display.uri"], a[href*="/record/display"], a[href*="eid="]',
    );
    var seen = {};
    for (var i = 0; i < links.length; i++) {
      var link = links[i];
      var url = absolute(link.getAttribute("href"));
      if (!url || seen[url]) continue;
      var title = stripTitlePrefix(link.textContent);
      if (title.length < 8) continue;
      seen[url] = true;

      var card =
        link.closest(
          'li, article, tr, [data-testid*="result"], [class*="result-item"], [class*="search-result"]',
        ) ||
        link.parentElement.parentElement ||
        link.parentElement;
      var cardText = clean(card ? card.textContent : "");
      var doiLink = card ? card.querySelector('a[href*="doi.org/"]') : null;
      var doi = doiLink ? doiFrom(doiLink.href || doiLink.textContent) : doiFrom(cardText);
      var yearMatch = cardText.match(/\b(?:19|20)\d{2}\b/);
      var year = yearMatch ? yearMatch[0] : "";
      var source = card
        ? card.querySelector(
            '[data-testid*="source"], [class*="source-title"], [class*="publication"]',
          )
        : null;
      var publication = source ? clean(source.textContent) : "";
      var eidMatch = url.match(/[?&]eid=([^&]+)/);
      addButton(link, {
        id: eidMatch ? "scopus-" + decodeURIComponent(eidMatch[1]) : "",
        url: url,
        pdfUrl: "",
        doi: doi,
        title: title,
        authors: scopusAuthors(card),
        publication: publication,
        year: year,
        abstract: "",
      });
    }
  };

  var cvf = function () {
    var titles = document.querySelectorAll("dt.ptitle");
    for (var i = 0; i < titles.length; i++) {
      var dt = titles[i];
      var link = dt.querySelector("a[href]");
      if (!link) continue;
      var title = stripTitlePrefix(link.textContent);
      if (!title) continue;
      var authors = [];
      var pdfUrl = "";
      var sibling = dt.nextElementSibling;
      var visited = 0;
      while (sibling && visited < 3) {
        if (sibling.tagName === "DD") {
          var inputs = sibling.querySelectorAll('input[name="query_author"]');
          for (var a = 0; a < inputs.length; a++) {
            var name = clean(inputs[a].getAttribute("value"));
            if (name) authors.push(name);
          }
          if (!pdfUrl) {
            var pdf = sibling.querySelector('a[href$=".pdf"], a[href*=".pdf"]');
            if (pdf) pdfUrl = absolute(pdf.getAttribute("href"));
          }
        } else if (sibling.tagName === "DT") {
          break;
        }
        sibling = sibling.nextElementSibling;
        visited += 1;
      }
      var yearMatch = location.pathname.match(/\b(?:19|20)\d{2}\b/);
      addButton(link, {
        id: uniqueId("cvf", absolute(link.getAttribute("href"))),
        url: absolute(link.getAttribute("href")),
        pdfUrl: pdfUrl,
        doi: "",
        title: title,
        authors: authors,
        publication: "",
        year: yearMatch ? yearMatch[0] : "",
        abstract: "",
      });
    }
  };

  var arxiv = function () {
    var pageId = arxivIdFrom(location.href);
    if (pageId) {
      var heading = document.querySelector("h1.title");
      if (!heading || entries[pageId]) return;
      var pageTitle = stripTitlePrefix(heading.textContent)
        .replace(/^Title:\s*/i, "")
        .trim();
      if (!pageTitle) return;
      addButton(heading, {
        id: pageId,
        branch: "arxiv",
        url: "https://arxiv.org/abs/" + pageId,
        pdfUrl: "",
        doi: "",
        title: pageTitle,
        authors: [],
        publication: "",
        year: "",
        abstract: "",
      });
      return;
    }

    var decorated = {};
    var addResult = function (idLink, titleElement) {
      if (!idLink || !titleElement) return;
      var id = arxivIdFrom(idLink.getAttribute("href"));
      if (!id || decorated[id] || entries[id]) return;
      var title = stripTitlePrefix(titleElement.textContent)
        .replace(/^Title:\s*/i, "")
        .trim();
      if (title.length < 4) return;
      decorated[id] = true;
      addButton(titleElement, {
        id: id,
        branch: "arxiv",
        url: "https://arxiv.org/abs/" + id,
        pdfUrl: "",
        doi: "",
        title: title,
        authors: [],
        publication: "",
        year: "",
        abstract: "",
      });
    };

    // Listing pages keep the title as plain text after the identifier link;
    // search results use the same pattern inside `li.arxiv-result`.
    var results = document.querySelectorAll("li.arxiv-result, dt");
    for (var r = 0; r < results.length; r++) {
      var result = results[r];
      var idLink = result.querySelector('a[href*="/abs/"]');
      if (!idLink) continue;
      if (result.tagName === "LI") {
        addResult(
          idLink,
          result.querySelector("p.title:not(.list-title)") || result.querySelector(".title"),
        );
      } else {
        var dd = result.nextElementSibling;
        addResult(idLink, dd && dd.tagName === "DD" ? dd.querySelector(".list-title") : null);
      }
    }

    var links = document.querySelectorAll('a[href*="/abs/"]');
    for (var i = 0; i < links.length; i++) {
      var link = links[i];
      var id = arxivIdFrom(link.getAttribute("href"));
      if (!id || decorated[id] || entries[id]) continue;
      var rawTitle = clean(link.textContent);
      if (!rawTitle || /^arxiv:/i.test(rawTitle) || /^\[?(?:pdf|html|other)\]?$/i.test(rawTitle)) {
        continue;
      }
      var title = stripTitlePrefix(rawTitle);
      if (title.length < 4) continue;
      decorated[id] = true;
      addButton(link, {
        id: id,
        branch: "arxiv",
        url: "https://arxiv.org/abs/" + id,
        pdfUrl: "",
        doi: "",
        title: title,
        authors: [],
        publication: "",
        year: "",
        abstract: "",
      });
    }
  };

  var decorate = function () {
    if (!document.body) return;
    if (site === "scholar") scholar();
    else if (site === "scopus") scopus();
    else if (site === "cvf") cvf();
    else if (site === "arxiv") arxiv();
  };

  var scheduled = false;
  var schedule = function () {
    if (scheduled) return;
    scheduled = true;
    window.requestAnimationFrame(function () {
      scheduled = false;
      decorate();
    });
  };

  var start = function () {
    installStyle();
    decorate();
    if (window.MutationObserver) {
      new MutationObserver(schedule).observe(document.documentElement, {
        childList: true,
        subtree: true,
      });
    }
    // These pages hydrate their result lists after the document-end script.
    var attempts = 0;
    var retry = function () {
      decorate();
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
          ? event.target.closest(".openlit-web-import")
          : null;
      if (!button) return;
      event.preventDefault();
      event.stopPropagation();
      if (button.getAttribute("data-state")) return;
      var id = button.getAttribute("data-paper-id");
      var entry = entries[id];
      if (!entry) return;
      button.setAttribute("data-state", "pending");
      button.textContent = "[导入中…]";
      button.disabled = true;
      post({
        type: "import",
        id: id,
        branch: entry.branch || "web",
        url: entry.url,
        pdfUrl: entry.pdfUrl,
        doi: entry.doi,
        title: entry.title,
        authors: entry.authors,
        publication: entry.publication,
        year: entry.year,
        abstract: entry.abstract,
        codeUrl: "",
        projectUrl: "",
      });
    },
    true
  );
})();
