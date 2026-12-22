<p align="center">
  <img src="img/icon-256.png" width="88" alt="OpenLiterature icon">
</p>

<h1 align="center">OpenLiterature</h1>

<p align="center">
  <a href="https://github.com/SaltGardenia/OpenLiterature/releases/latest"><img src="img/badge-windows.svg" height="28" alt="Download for Windows"></a>
  <a href="https://github.com/SaltGardenia/OpenLiterature/releases/latest"><img src="img/badge-macos.svg" height="28" alt="Download for macOS"></a>
  <a href="https://github.com/SaltGardenia/OpenLiterature/releases/latest"><img src="img/badge-linux.svg" height="28" alt="Download for Linux"></a>
</p>

<p align="center">
  <a href="LICENSE"><img src="img/badge-license.svg" height="28" alt="License: Apache-2.0"></a>
  <img src="img/badge-rust.svg" height="28" alt="Built with Rust 2024">
  <img src="img/badge-qq.svg" height="28" alt="QQ Group: 1067469631">
  <a href="README.md"><img src="img/badge-chinese.svg" height="28" alt="Language: 中文"></a>
</p>

> Hello — this is a modern, minimal reference manager with deep AI integration for efficient literature management.
> Built with Rust and GPUI for high performance and a low footprint.
> Here, every need can become a single sentence to the Agent.
> Supports skills and MCP.

<p align="center">
  <img src="img/1.png" alt="OpenLiterature main window" width="100%">
</p>

<p align="center">
  <img src="img/2.1.png" alt="Relationship graph" width="49%">
  <img src="img/2.2.png" alt="Paper detail page" width="49%">
</p>

<p align="center">
  <img src="img/2.3.png" alt="Template management" width="49%">
  <img src="img/2.4.png" alt="Prompt cards" width="49%">
</p>

<p align="center">
  <img src="img/3.png" alt="OpenLiterature vs. Zotero memory usage" width="100%">
</p>

<p align="center">
  <img src="img/4.png" alt="OpenLiterature vs. Zotero disk usage" width="100%">
</p>

### Can't imagine what AI-powered literature management looks like? Just describe what you need in one sentence.

### 1. Library migration and consolidation

- Migrate an entire local Zotero library into OpenLiterature while preserving collection hierarchy, tags, notes, annotations, attachments, and citation relationships.
- Migrate libraries from Mendeley, EndNote, and ReadCube into Zotero, automatically reconciling differences in metadata fields between applications.
- Import PDFs scattered across multiple drives, download folders, and cloud storage into a single library.
- Scan every PDF in a given directory, identify papers by DOI, title, author, and abstract, then match them to existing records and fill in missing metadata.
- Merge multiple Zotero libraries, detect duplicate records, and preserve all attachments, notes, tags, and collection memberships.
- Merge a shared lab library with a personal library while distinguishing personal favorites from team-shared resources.
- Move an entire library from an old computer to a new one and automatically repair broken attachment paths.
- Batch-import libraries in BibTeX, RIS, CSL JSON, and other formats, restoring the original classification structure wherever possible.
- Split a library into personal, course, and project libraries according to specified rules.
- Export all Zotero notes, annotations, and attachments as a standalone Markdown knowledge base.

### 2. Library health checks and intelligent repair

- Check every record for missing titles, authors, DOIs, journals, conferences, years, volumes, and page numbers.
- Automatically repair malformed author names, journal names, conference names, and publication information.
- Compare Crossref, OpenAlex, publisher pages, and other sources to find metadata conflicts and select the most trustworthy source.
- Remove duplicate records and merge their attachments, notes, annotations, tags, and collection relationships.
- Check whether PDFs are corrupted, encrypted, unparsable, or mismatched with their records.
- Find attachments without parent records, broken file links, and orphaned notes.
- Distinguish preprints from formally published versions, establish version relationships, and avoid treating them as ordinary duplicates.
- Check for papers that have been retracted, corrected, or affected by other significant publication-status changes.
- Detect inconsistencies in title capitalization, author abbreviations, DOI formatting, and similar fields.
- Standardize PDF file naming, for example `Year_FirstAuthor_Title.pdf`.
- Find items that belong to no collection and suggest appropriate collections.
- Clean up unused tags, duplicate tags, and tags with near-identical meanings.

### 3. Literature search and automated collection

- Search for high-quality papers from the last three years in a research area, filtered by venue, journal, and year.
- Starting from a seed paper, find its references, citing papers, and related work.
- Automatically build search queries from a research question and run them across multiple scholarly databases.
- Find classic papers, milestone papers, and the latest advances in a field.
- Automatically retrieve all papers on a given topic from specified conferences such as CVPR, ICCV, NeurIPS, and ICLR.
- Collect representative recent work by a specified author based on their research focus.
- Locate the formal published version, author-hosted version, and downloadable open-access PDF of a paper.
- Discover code, datasets, project pages, and supplementary materials associated with a paper.
- Identify important papers missing from the user's existing library.
- Continuously monitor new papers matching specified keywords, authors, labs, or conferences.
- Filter search results at three levels: title, abstract, and full text.
- Record search, deduplication, screening, and exclusion steps according to systematic-review standards such as PRISMA.

### 4. Intelligent classification and library restructuring

- Automatically build a multi-level collection structure from paper titles, abstracts, and full text.
- Restructure a flat library into a hierarchical research taxonomy.
- Assign a paper to multiple research areas instead of forcing it into a single category.
- Build a multi-dimensional tagging system based on research questions, methods, datasets, and evaluation metrics.
- Unify synonymous tags, such as 3D Gaussian Splatting, 3DGS, and Gaussian Splatting.
- Identify interdisciplinary areas in an existing taxonomy and automatically create cross-reference collections.
- Adjust the classification structure dynamically as research progresses.
- Generate a classification rationale for every paper, backed by evidence from the text.
- Automatically place newly imported papers into the most appropriate collections.
- Create project-specific sub-libraries based on the user's research projects.
- Identify long-unused collections and suggest merging, splitting, or archiving them.
- Unify different versions of the same paper under a single literature entity.

### 5. Batch PDF processing and intelligent reading

- Translate every English abstract in the library into Chinese and write it back to the corresponding record.
- Convert all PDFs in a specified collection to Markdown while preserving headings, sections, formulas, tables, and image references.
- Batch-extract abstracts, keywords, research contributions, methods, experimental results, and limitations from papers.
- Automatically identify formulas in papers and generate explanations and symbol tables.
- Extract all tables from papers and convert them to Excel or Markdown.
- Extract architecture diagrams, flowcharts, and experimental visualizations from papers and build an image index.
- Automatically generate detailed reading notes in Chinese for every paper.
- Generate a chapter-by-chapter reading guide for a specified paper.
- Highlight and annotate key passages in PDFs and write them back to Zotero.
- Batch-generate notes in a consistent format using a user-specified reading template.
- Run OCR on scanned papers to restore searchable text.
- Identify mathematical formulas, algorithm pseudocode, and experimental configurations in papers.
- Compare different versions of the same paper.
- Split long papers into chapter-sized reading tasks suitable for incremental study.
- Automatically extract datasets, GitHub repositories, and project pages mentioned in papers.

### 6. Cross-paper knowledge extraction and comparison

- Extract knowledge along consistent dimensions from every paper in a specified collection.
- Compare the network architectures, loss functions, optimization strategies, and training data used across papers.
- Measure how often different technical approaches are used in a research area.
- Compare how different papers approach the same research question.
- Identify contradictory conclusions and discrepancies in experimental results across papers.
- Analyze how a technical approach evolved from its initial proposal to later improvements.
- Identify datasets, baseline models, and evaluation metrics reused across papers.
- Extract common experimental setups and default hyperparameters in a field.
- Automatically generate a cross-paper method comparison matrix.
- Distinguish work that merely reuses existing methods from work that introduces genuinely new mechanisms.
- Assess whether experiments across papers are comparable, for example whether datasets, training budgets, and compute resources are consistent.
- Identify branches within a research area's technical roadmap.
- Determine whether technical inheritance relationships exist between papers based on evidence.

### 7. Citation networks and academic lineage analysis

- Trace classic references backward from a seed paper.
- Trace the latest work citing a paper forward.
- Build a citation network for a specified research area.
- Identify foundational papers, key improvements, and representative work in a field.
- Detect successive iterations along the same technical line.
- Analyze how a paper's core idea has been inherited, modified, or rejected by later work.
- Find low-citation papers that are technically inspiring.
- Identify distinct research branches stemming from a paper.
- Identify core nodes in a research area using citation networks and paper content.
- Find papers that bridge two research areas.
- Automatically generate a timeline of academic development in a field.
- Track the research trajectories of specified labs, teams, and authors.

### 8. Research gaps and innovation mining

- Extract unresolved problems from large collections of papers.
- Identify limitations that are repeatedly mentioned but remain unsolved in a research area.
- Compare the capability boundaries of different research directions.
- Identify task scenarios not covered by existing work.
- Find research questions that lack reliable supervision signals.
- Identify ideas that can be transferred between technical directions.
- Derive potential interdisciplinary research directions from existing papers.
- Find research areas that lack standardized benchmarks.
- Identify shortcomings of existing methods in datasets, evaluation metrics, or experimental setups.
- Propose potential research topics based on trends in recent papers.
- Check an innovative idea against prior work to find possible collisions.
- Evaluate how an idea differs from existing work and generate an innovation evidence matrix.

### 9. Project–literature association management

- Create a dedicated literature collection for each research project.
- Automatically determine which research projects a paper is relevant to.
- Link a paper's methods, formulas, datasets, and experimental results to a project.
- Record how a paper inspired the current project.
- Associate a project's research questions with relevant papers.
- Automatically update the status of to-read, read, and priority papers based on project progress.
- Maintain a separate reference library for each project.
- Identify important unread papers in a project that may affect its research direction.
- Compare literature overlap across multiple research projects.
- Link conference submissions, experiment iterations, and paper writing to the corresponding literature.
- Recommend papers to read next based on a project's technical approach.

### 10. Paper writing and citation automation

- Automatically generate BibTeX files from existing literature.
- Generate IEEE, ACM, APA, and other citation formats for a specified set of papers.
- Check LaTeX documents for missing citations.
- Automatically find references for technical claims in a paper.
- Determine whether a citation actually supports the statement it is attached to.
- Check consistency between in-text citations and BibTeX entries.
- Replace outdated BibTeX entries with the latest metadata.
- Merge multiple .bib files and remove duplicates.
- Standardize BibTeX key naming conventions.
- Find citations that appear in the text but are missing from the reference list.
- Find references that are never cited in the text.
- Automatically insert Zotero references into Word or LaTeX documents.
- Adjust reference formatting to a specified journal or conference template.
- Automatically add citations for related work.
- Audit citation coverage in an existing Related Work section.
- Check whether a claim relies on only one paper and needs more evidence.
- Map citations to their source passages to simplify review and revision.

### 11. Literature quality and credibility review

- Check whether a paper has been retracted.
- Check whether a paper has published a correction notice.
- Check whether a cited paper is involved in major controversy.
- Identify substantive differences between preprints and formally published versions.
- Check whether a paper was published in a specified conference or journal.
- Verify a paper's DOI, publisher, volume, issue, and publication year.
- Check whether code and dataset links associated with a paper are still valid.
- Identify potentially unreliable publication sources.
- Detect anomalies in a paper's datasets, experimental setup, and evaluation metrics.
- Check citations for obvious mismatches.
- Grade the credibility of cited sources.
- Mark retraction, erratum, preprint, and other statuses in the library.

### 12. Continuous monitoring and proactive library management

- Monitor new papers matching specified keywords every day.
- Monitor accepted papers at specified conferences every week.
- Monitor the latest research from specified authors and labs.
- Monitor citation growth and follow-up work for a paper.
- Monitor whether a preprint has been formally published.
- Monitor the retraction and correction status of papers.
- Periodically scan local PDF folders and automatically import new papers.
- Generate a weekly research progress report.
- Proactively alert the user to new papers highly relevant to current projects.
- Proactively analyze new technical directions that emerge in a research area.
- Automatically identify new papers that may affect current research conclusions.
- Adjust the weekly reading plan based on the user's reading progress.
- Remind the user about important papers that have gone unread for a long time.
- Generate a monthly report on library growth and changes in research directions.

### 13. Systematic reviews and evidence synthesis

- Generate a database search strategy from a research question.
- Automatically screen literature against inclusion and exclusion criteria.
- Perform an initial screening based on titles and abstracts.
- Perform a second screening based on full text.
- Record the reason for excluding each paper.
- Automatically generate PRISMA flow data.
- Extract study populations, methods, interventions, and outcomes.
- Build a research evidence matrix.
- Assess consistency and heterogeneity of conclusions across studies.
- Assist in evaluating study quality and risk of bias.
- Summarize experimental results across studies.
- Generate a traceable first draft of a systematic review.

### 14. Cross-application research workflows

- Bidirectionally link Zotero literature with an Obsidian knowledge base.
- Sync literature notes to Notion.
- Sync a paper's code repository information to a GitHub project.
- Automatically clone relevant code repositories from GitHub links in papers.
- Automatically download datasets and supplementary materials associated with papers.
- Generate executable experiment configuration files from a paper's experimental setup.
- Convert algorithms from papers into Markdown technical documentation.
- Convert formulas from papers into LaTeX.
- Organize experimental results from papers into Excel.
- Convert reading notes into academic presentation slides.
- Generate group-meeting presentation materials from paper content.
- Link papers and project progress to a task management system.
- Create GitHub issues for work to be implemented based on technical approaches in the literature.
