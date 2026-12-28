(function () {
  "use strict";

  if (window.top !== window) return;

  var host = location.hostname.toLowerCase();
  var matchHost = function (suffix) {
    return host === suffix || host.slice(-(suffix.length + 1)) === "." + suffix;
  };
  // Catalog host -> online-source id. The four sites with dedicated adapters
  // keep their row parsers; every other catalog entry uses the generic
  // article/listing adapter below.
  var source = "";
  if (host.indexOf("scholar.google.") === 0) source = "scholar";
  else if (matchHost("cnki.net")) source = "cnki";
  else if (matchHost("wanfangdata.com.cn")) source = "wanfang";
  else if (matchHost("cqvip.com")) source = "vip";
  else if (matchHost("sinomed.ac.cn")) source = "sinomed";
  else if (matchHost("scopus.com")) source = "scopus";
  else if (host === "openaccess.thecvf.com") source = "cvf";
  else if (matchHost("arxiv.org")) source = "arxiv";
  else if (matchHost("openreview.net")) source = "openreview";
  else if (matchHost("dblp.org")) source = "dblp";
  else if (matchHost("semanticscholar.org")) source = "semanticscholar";
  else if (matchHost("paperswithcode.com")) source = "paperswithcode";
  else if (matchHost("huggingface.co")) source = "huggingface";
  else if (matchHost("papers.cool")) source = "coolpaper";
  else if (matchHost("sciencedirect.com")) source = "sciencedirect";
  else if (matchHost("dl.acm.org")) source = "acm";
  else if (matchHost("ieeexplore.ieee.org")) source = "ieee";
  else if (matchHost("link.springer.com")) source = "springer";
  else if (matchHost("pubmed.ncbi.nlm.nih.gov")) source = "pubmed";
  else if (matchHost("europepmc.org")) source = "europepmc";
  else if (matchHost("biorxiv.org")) source = "biorxiv";
  else if (matchHost("medrxiv.org")) source = "medrxiv";
  else if (matchHost("inspirehep.net")) source = "inspirehep";
  else if (matchHost("ui.adsabs.harvard.edu")) source = "ads";
  else if (matchHost("zbmath.org")) source = "zbmath";
  else if (matchHost("chemrxiv.org")) source = "chemrxiv";
  else if (matchHost("papers.ssrn.com")) source = "ssrn";
  else if (matchHost("ideas.repec.org")) source = "repec";
  else if (matchHost("nber.org")) source = "nber";
  else if (matchHost("psyarxiv.com")) source = "psyarxiv";
  else if (matchHost("openalex.org")) source = "openalex";
  else if (matchHost("search.crossref.org")) source = "crossref";
  else if (matchHost("doaj.org")) source = "doaj";
  if (!source) return;
  var site =
    source === "scholar" ||
    source === "scopus" ||
    source === "cvf" ||
    source === "arxiv" ||
    source === "cnki" ||
    source === "wanfang" ||
    source === "vip" ||
    source === "sinomed"
      ? source
      : "generic";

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

  var textAt = function (root, selectors) {
    for (var s = 0; s < selectors.length; s++) {
      var nodes = root.querySelectorAll(selectors[s]);
      for (var i = 0; i < nodes.length; i++) {
        var text = clean(nodes[i].textContent);
        if (text) return text;
      }
    }
    return "";
  };

  var hrefAt = function (root, selectors) {
    for (var s = 0; s < selectors.length; s++) {
      var nodes = root.querySelectorAll(selectors[s]);
      for (var i = 0; i < nodes.length; i++) {
        var href = absolute(nodes[i].getAttribute("href"));
        if (href) return href;
      }
    }
    return "";
  };

  var cleanPerson = function (value) {
    return clean(value)
      .replace(/[\[\(（][^\]\)）]*[\]\)）]/g, "")
      .replace(/\d+$/g, "")
      .replace(/[†‡*∗]/g, "")
      .replace(/^[,\s;；、]+|[,\s;；、]+$/g, "");
  };

  var namesIn = function (value) {
    var names = [];
    var parts = String(value || "").split(/[;；,，、]/);
    for (var i = 0; i < parts.length; i++) {
      var name = cleanPerson(parts[i]);
      if (name && name.length <= 80 && names.indexOf(name) === -1) names.push(name);
    }
    return names;
  };

  var namesFrom = function (root, selectors) {
    var names = [];
    for (var s = 0; s < selectors.length; s++) {
      var nodes = root.querySelectorAll(selectors[s]);
      for (var i = 0; i < nodes.length; i++) {
        var found = namesIn(nodes[i].textContent);
        for (var n = 0; n < found.length; n++) {
          if (names.indexOf(found[n]) === -1) names.push(found[n]);
        }
      }
    }
    return names;
  };

  /// Reads a value from CNKI row labels or CQVIP horizontal detail fields.
  var labeledValue = function (labels) {
    var nodes = document.querySelectorAll(
      '[class^="rowtit"], .horizontalData-name, .Container-item-title',
    );
    for (var i = 0; i < nodes.length; i++) {
      var label = clean(nodes[i].textContent)
        .replace(/[：:]\s*$/, "")
        .replace(/\s/g, "");
      if (labels.indexOf(label) === -1) continue;
      var row = nodes[i].parentElement;
      if (!row) continue;
      var clone = row.cloneNode(true);
      var labelNode = clone.querySelector(
        '[class^="rowtit"], .horizontalData-name, .Container-item-title',
      );
      if (labelNode) labelNode.remove();
      var value = clean(clone.textContent).replace(/^[：:]\s*/, "");
      if (value) return value;
    }
    return "";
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
      ".openlit-web-floating{position:fixed;right:18px;bottom:18px;z-index:2147483000;margin:0;}" +
      ".openlit-web-floating .openlit-web-import{background:#ffffff;box-shadow:0 2px 10px rgba(15,23,42,.18);padding:4px 10px;}" +
      "@media (prefers-color-scheme: dark){.openlit-web-import{border-color:#6ea8fe;color:#6ea8fe;}.openlit-web-import:hover{background:#1c2c42;}.openlit-web-import[data-state=done]{color:#4ade80;border-color:#166534;}.openlit-web-floating .openlit-web-import{background:#111827;}}";
    root.appendChild(style);
  };

  var addButton = function (anchor, meta) {
    if (!anchor || !anchor.parentNode) return;
    var next = anchor.nextElementSibling;
    if (next && next.classList && next.classList.contains("openlit-web-actions")) {
      return;
    }
    var id = meta.id || uniqueId(site || source, meta.url || meta.title);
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

  /// Article pages without a heading get a small fixed import control instead
  /// of a button floating mid-layout.
  var addFloating = function (meta) {
    if (!document.body || document.querySelector(".openlit-web-floating")) return;
    var id = meta.id || uniqueId(source, meta.url || meta.title);
    meta.id = id;
    entries[id] = meta;
    var actions = document.createElement("div");
    actions.className = "openlit-web-actions openlit-web-floating notranslate";
    var button = document.createElement("button");
    button.type = "button";
    button.className = "openlit-web-import notranslate";
    button.textContent = "[导入OpenLiterature]";
    button.title = "导入到 OpenLiterature";
    button.setAttribute("data-paper-id", id);
    actions.appendChild(button);
    document.body.appendChild(actions);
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

  var cnkiTitle = function (heading) {
    if (!heading) return "";
    var clone = heading.cloneNode(true);
    var remove = ["br + span", ".type", ".mt-trans", "#corr-video"];
    for (var i = 0; i < remove.length; i++) {
      var nodes = clone.querySelectorAll(remove[i]);
      for (var n = 0; n < nodes.length; n++) nodes[n].remove();
    }
    return stripTitlePrefix(clone.textContent).replace(/\s+/g, " ").trim();
  };

  var cnkiArticle = function () {
    var heading =
      document.querySelector(".wx-tit > h1") || document.querySelector(".wx-tit h1");
    if (!heading) return null;
    var title = cnkiTitle(heading);
    if (!title || title.length < 4) return null;
    var authorRoot = document.querySelector("#authorpart");
    var authors = [];
    if (authorRoot) {
      var links = authorRoot.querySelectorAll("a");
      if (links.length) {
        for (var i = 0; i < links.length; i++) {
          var name = cleanPerson(links[i].textContent);
          if (name && authors.indexOf(name) === -1) authors.push(name);
        }
      } else {
        authors = namesIn(authorRoot.textContent);
      }
    }
    var pubInfo = textAt(document, [".top-tip"]);
    var publication = clean(pubInfo.split(/[.。]/)[0]);
    var meta = {
      id: uniqueId("cnki", location.href),
      branch: "web",
      url: location.href,
      pdfUrl: hrefAt(document, [
        ".btn-dlpdf a[href]",
        "#pdfDown[href]",
        'a[href*="/download/"][href*="filename="]',
      ]),
      doi: labeledValue(["DOI"]) || doiFromUrl(location.href),
      title: title,
      authors: authors,
      publication: publication,
      // Online-first articles print the publication date outside `.top-tip`.
      year: yearFrom(pubInfo) || yearFrom(textAt(document, [".head-time"])),
      abstract: textAt(document, [".abstract-text", ".abstract"]),
    };
    return { heading: heading, meta: meta };
  };

  var cnki = function () {
    var article = cnkiArticle();
    if (article) {
      addButton(article.heading, article.meta);
      return;
    }
    var rows = document.querySelectorAll(".result-table-list > tbody > tr");
    for (var i = 0; i < rows.length; i++) {
      var row = rows[i];
      var link =
        row.querySelector(".name a[href]") ||
        row.querySelector('a[href*="dbcode="][href*="filename="]');
      if (!link) continue;
      var title = stripTitlePrefix(
        clean((row.querySelector(".name") || link).textContent),
      );
      if (title.length < 4 || title.length > 400) continue;
      var rowText = clean(row.textContent);
      var authors = namesFrom(row, [".author a"]);
      if (!authors.length) authors = namesFrom(row, [".author"]);
      addButton(link, {
        id: uniqueId("cnki", absolute(link.getAttribute("href")) || title),
        branch: "web",
        url: absolute(link.getAttribute("href")),
        pdfUrl: hrefAt(row, ['a[href$=".pdf"]']),
        doi: doiFrom(rowText),
        title: title,
        authors: authors,
        publication: textAt(row, [".source"]),
        year: yearFrom(textAt(row, [".date"]) || rowText),
        abstract: "",
      });
    }
    if (!rows.length) generic();
  };

  var wanfangArticle = function () {
    var titleNode = document.querySelector(".detailTitleCN");
    if (!titleNode) return null;
    var clone = titleNode.cloneNode(true);
    var miner = clone.querySelector(".miner");
    if (miner) miner.remove();
    var title = clean(clone.textContent);
    if (!title || title.length < 3) return null;
    var pubInfo = textAt(document, [".publishData > .item + *", ".publishData"]);
    return {
      heading: titleNode,
      meta: {
        id: uniqueId("wanfang", location.href),
        branch: "web",
        url: location.href,
        pdfUrl: hrefAt(document, ['a[href*="oss.wanfangdata.com.cn"]']),
        doi: clean(textAt(document, [".doiStyle a", ".doiStyle"])) ||
          labeledValue(["DOI"]) ||
          doiFromUrl(location.href),
        title: title,
        authors: namesFrom(document, [
          ".author.detailTitle .itemUrl a",
          ".author .itemUrl a",
          ".author.detailTitle a",
        ]),
        publication: clean(textAt(document, [".periodicalName"]).replace(/\(([^)]+)\)$/, "（$1）")),
        year: yearFrom(pubInfo),
        abstract: textAt(document, [".summary > .item + *", ".abstract > .itemUrl", ".abstract"]),
      },
    };
  };

  var wanfang = function () {
    var article = wanfangArticle();
    if (article) {
      addButton(article.heading, article.meta);
      return;
    }
    var rows = document.querySelectorAll("div.normal-list");
    for (var i = 0; i < rows.length; i++) {
      var row = rows[i];
      var titleNode = row.querySelector(".title");
      var hidden = textAt(row, ["span.title-id-hidden"]);
      if (!titleNode || !hidden) continue;
      var parts = hidden.split("_");
      var type = parts[0] || "periodical";
      var id = parts[1] || "";
      if (!id) continue;
      var url = "https://d.wanfangdata.com.cn/" + type + "/" + id;
      var title = stripTitlePrefix(clean(titleNode.textContent));
      if (title.length < 4) continue;
      addButton(titleNode, {
        id: uniqueId("wanfang", url),
        branch: "web",
        url: url,
        pdfUrl: "",
        doi: doiFrom(clean(row.textContent)),
        title: title,
        authors: namesFrom(row, [".author a", ".author"]),
        publication: textAt(row, [".source"]),
        year: yearFrom(clean(row.textContent)),
        abstract: "",
      });
    }
    var items = document.querySelectorAll("wf-article-list > wf-article-item");
    for (var j = 0; j < items.length; j++) {
      var item = items[j];
      var input = item.querySelector("input[value]");
      var docuid = item.querySelector("input[docuid]");
      if (!input || !docuid) continue;
      var itemTitle = clean(input.getAttribute("value"));
      if (itemTitle.length < 4) continue;
      addButton(input, {
        id: uniqueId("wanfang", docuid.getAttribute("docuid")),
        branch: "web",
        url:
          "https://d.wanfangdata.com.cn/periodical/" +
          encodeURIComponent(docuid.getAttribute("docuid")),
        pdfUrl: "",
        doi: "",
        title: itemTitle,
        authors: [],
        publication: "",
        year: "",
        abstract: "",
      });
    }
    if (!rows.length && !items.length) generic();
  };

  var vip = function () {
    var titleNode =
      document.querySelector(".titleName") ||
      document.querySelector(".article-title") ||
      document.querySelector("h1");
    var isArticle = /\/doc\/[a-z]+\/\d+/i.test(location.pathname);
    if (titleNode && (isArticle || document.querySelector(".titleDescription"))) {
      var title = stripTitlePrefix(clean(titleNode.textContent));
      if (title.length >= 3) {
        addButton(titleNode, {
          id: uniqueId("vip", location.href),
          branch: "web",
          url: location.href,
          pdfUrl: hrefAt(document, ['a[href$=".pdf"]', 'a[href*="/pdf"]']),
          doi: labeledValue(["DOI"]) || doiFromUrl(location.href),
          title: title,
          authors: namesFrom(document, [
            ".author a",
            ".writer a",
            ".author-list a",
            '[class*="author"] a',
          ]),
          publication: textAt(document, [
            ".journal-name",
            ".periodical-name",
            ".source",
          ]),
          year: yearFrom(location.pathname) || yearFrom(textAt(document, [".titleDescription"])),
          abstract: textAt(document, [
            ".article-abstract",
            ".abstract",
            ".summary",
            '[class*="abstract"]',
          ]),
        });
        return;
      }
    }
    var links = document.querySelectorAll(
      '.searchTitle a.title, .periodical-detail .cell > a[href*="/doc/"]',
    );
    for (var i = 0; i < links.length; i++) {
      var link = links[i];
      var titleText = stripTitlePrefix(clean(link.textContent));
      if (titleText.length < 4) continue;
      var card =
        link.closest("li, .search-item, .result-item, .periodical-detail .cell") ||
        link.parentElement;
      addButton(link, {
        id: uniqueId("vip", absolute(link.getAttribute("href")) || titleText),
        branch: "web",
        url: absolute(link.getAttribute("href")),
        pdfUrl: "",
        doi: doiFrom(clean(card ? card.textContent : "")),
        title: titleText,
        authors: namesFrom(card || document, [".author a", ".author"]),
        publication: textAt(card || document, [".source", ".journal-name"]),
        year: yearFrom(clean(card ? card.textContent : "")),
        abstract: "",
      });
    }
    if (!links.length) generic();
  };

  var sinomed = function () {
    var titleNode =
      document.querySelector(".detailTitle") ||
      document.querySelector(".article-title") ||
      document.querySelector(".titleName") ||
      document.querySelector("h1");
    var isArticle = /\/detail\.do|\/detail\//i.test(location.pathname + location.search);
    if (titleNode && isArticle) {
      var title = stripTitlePrefix(clean(titleNode.textContent));
      if (title.length >= 3) {
        addButton(titleNode, {
          id: uniqueId("sinomed", location.href),
          branch: "web",
          url: location.href,
          pdfUrl: hrefAt(document, ['a[href$=".pdf"]', 'a[href*="/pdf"]']),
          doi: labeledValue(["DOI"]) || doiFromUrl(location.href),
          title: title,
          authors: namesFrom(document, [
            ".author a",
            ".authors a",
            ".authorList a",
            '[class*="author"] a',
          ]),
          publication: clean(
            textAt(document, [
              ".journal",
              ".source",
              ".periodical",
              '[class*="source"]',
            ]),
          ).replace(/\b(?:19|20)\d{2}\b.*$/, "").trim(),
          year: yearFrom(textAt(document, [".source", ".journal"])) || yearFrom(location.href),
          abstract: textAt(document, [
            ".abstract",
            ".summary",
            '[class*="abstract"]',
          ]),
        });
        return;
      }
    }
    var links = document.querySelectorAll(
      'a[href*="detail.do"], a[href*="/detail/"]',
    );
    for (var i = 0; i < links.length; i++) {
      var link = links[i];
      var titleText = stripTitlePrefix(clean(link.textContent));
      if (titleText.length < 4 || titleText.length > 400) continue;
      addButton(link, {
        id: uniqueId("sinomed", absolute(link.getAttribute("href")) || titleText),
        branch: "web",
        url: absolute(link.getAttribute("href")),
        pdfUrl: "",
        doi: doiFrom(clean(link.parentElement ? link.parentElement.textContent : "")),
        title: titleText,
        authors: [],
        publication: "",
        year: yearFrom(clean(link.parentElement ? link.parentElement.textContent : "")),
        abstract: "",
      });
    }
    if (!links.length) generic();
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

  var metaContent = function (name) {
    var nodes = document.querySelectorAll(
      'meta[name="' + name + '"], meta[property="' + name + '"]',
    );
    for (var i = 0; i < nodes.length; i++) {
      var value = clean(nodes[i].getAttribute("content"));
      if (value) return value;
    }
    return "";
  };

  var metaContents = function (names) {
    var values = [];
    for (var n = 0; n < names.length; n++) {
      var nodes = document.querySelectorAll(
        'meta[name="' + names[n] + '"], meta[property="' + names[n] + '"]',
      );
      for (var i = 0; i < nodes.length; i++) {
        var value = clean(nodes[i].getAttribute("content"));
        if (!value) continue;
        var parts = value.split(/[;|]/);
        for (var p = 0; p < parts.length; p++) {
          var name = clean(parts[p]);
          if (name && values.indexOf(name) === -1) values.push(name);
        }
      }
    }
    return values;
  };

  var doiFromUrl = function (value) {
    var text = "";
    try {
      text = decodeURIComponent(String(value || ""));
    } catch (e) {
      text = String(value || "");
    }
    var match = text.match(/10\.\d{4,9}\/[^\s"<>?#&]+/);
    return match ? match[0].replace(/[.,;)\]}'"]+$/, "") : "";
  };

  var yearFrom = function (value) {
    var match = clean(value).match(/\b(?:19|20)\d{2}\b/);
    return match ? match[0] : "";
  };

  /// Metadata shared by repository and publisher article pages.
  var articleMeta = function () {
    var title =
      metaContent("citation_title") ||
      metaContent("dc.title") ||
      metaContent("og:title") ||
      metaContent("twitter:title");
    var heading = document.querySelector("h1");
    if (!title && heading) title = clean(heading.textContent);
    title = stripTitlePrefix(title || "");
    if (!title || title.length < 4) return null;
    var doi =
      doiFrom(metaContent("citation_doi")) ||
      doiFrom(metaContent("dc.identifier")) ||
      doiFrom(metaContent("dc.identifier.doi")) ||
      doiFromUrl(location.href);
    var hasCitation = !!metaContent("citation_title");
    var isForum = source === "openreview" && /[?&]id=/.test(location.search);
    if (!hasCitation && !doi && !(isForum && heading)) {
      return null;
    }
    var authors = metaContents([
      "citation_author",
      "citation_authors",
      "dc.creator",
      "dc.contributor",
    ]);
    var publication =
      metaContent("citation_journal_title") ||
      metaContent("citation_conference_title") ||
      metaContent("citation_inbook_title") ||
      metaContent("citation_book_title");
    var pdfUrl = metaContent("citation_pdf_url").split("||")[0];
    return {
      id: uniqueId(source, doi || location.href),
      branch: "web",
      source: source,
      url: location.href,
      pdfUrl: absolute(pdfUrl),
      doi: doi,
      title: title,
      authors: authors,
      publication: publication,
      year: yearFrom(
        metaContent("citation_publication_date") ||
          metaContent("citation_date") ||
          metaContent("citation_year") ||
          metaContent("citation_online_date") ||
          metaContent("dc.date"),
      ),
      abstract:
        metaContent("citation_abstract") ||
        metaContent("dc.description") ||
        metaContent("description") ||
        metaContent("og:description"),
    };
  };

  var paperLikeLink = function (href) {
    var url;
    try {
      url = new URL(href, location.href);
    } catch (e) {
      return false;
    }
    if (url.protocol !== "http:" && url.protocol !== "https:") return false;
    if (source === "openreview") {
      // Forums are the paper pages; group/profile links share the `id` query.
      return /^\/(?:forum|pdf)\/?$/i.test(url.pathname) && /[?&]id=/.test(url.search);
    }
    var path = decodeURIComponent(url.pathname + url.search);
    if (/10\.\d{4,9}\//.test(path)) return true;
    if (
      /[?&](?:id|paperid|paper_id|documentid|arnumber|pii|eid|abstract_id|abstractid)=/i.test(
        path,
      )
    ) {
      return true;
    }
    if (matchHost("ideas.repec.org") && /^\/(?:a|p|h|c)\//.test(url.pathname)) return true;
    if (matchHost("psyarxiv.com") && /^\/[a-z0-9]{5}\/?$/i.test(url.pathname)) return true;
    if (/^\/\d{5,12}\/?$/.test(url.pathname)) return true;
    return /\/(?:abs|abstract|pdf|paper|papers|publication|publications|article|articles|record|records|rec|document|documents|doi|fulltext|full|content|download|doc|works|literature)\//i.test(
      path,
    );
  };

  var generic = function () {
    var article = articleMeta();
    if (article) {
      var heading = document.querySelector("h1");
      if (heading && heading.parentNode) addButton(heading, article);
      else addFloating(article);
      return;
    }
    var links = document.querySelectorAll("a[href]");
    var seen = {};
    var added = 0;
    for (var i = 0; i < links.length && added < 80; i++) {
      var link = links[i];
      var title = stripTitlePrefix(link.textContent);
      if (title.length < 12 || title.length > 400) continue;
      var href = absolute(link.getAttribute("href"));
      if (!href || seen[href] || !paperLikeLink(href)) continue;
      seen[href] = true;
      addButton(link, {
        id: uniqueId(source, href),
        branch: "web",
        source: source,
        url: href,
        pdfUrl: /\.pdf(?:[?#]|$)/i.test(href) ? href : "",
        doi: doiFromUrl(href),
        title: title,
        authors: [],
        publication: "",
        year: yearFrom(href),
        abstract: "",
      });
      added += 1;
    }
  };

  var decorate = function () {
    if (!document.body) return;
    if (site === "scholar") scholar();
    else if (site === "scopus") scopus();
    else if (site === "cvf") cvf();
    else if (site === "cnki") cnki();
    else if (site === "wanfang") wanfang();
    else if (site === "vip") vip();
    else if (site === "sinomed") sinomed();
    else if (site === "arxiv") arxiv();
    else if (site === "generic") generic();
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
        source: entry.source || source,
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
