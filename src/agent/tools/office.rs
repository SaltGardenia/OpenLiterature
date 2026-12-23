//! Office deliverables: XLSX tables and a minimal PPTX deck builder.

use std::{
    fs::File,
    io::Write,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use rust_xlsxwriter::Workbook;

use super::{ToolOutcome, open_library, resolve_allowed_path};

pub fn specs() -> Vec<Value> {
    vec![
        json!({
            "type": "function",
            "function": {
                "name": "export_xlsx",
                "description": "Write an Excel workbook. Pass headers+rows for arbitrary tables, or item_ids/collection_id to export library metadata (title, authors, year, venue, DOI, tags, status).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": {"type": "string", "description": "Defaults to exports/<name>.xlsx inside the library."},
                        "sheet_name": {"type": "string", "default": "Sheet1"},
                        "headers": {"type": "array", "items": {"type": "string"}},
                        "rows": {"type": "array", "items": {"type": "array", "items": {}}},
                        "item_ids": {"type": "array", "items": {"type": "integer"}},
                        "collection_id": {"type": "integer"}
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "export_pptx",
                "description": "Create a simple PowerPoint deck from title/bullets slides, suitable for a group meeting report.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": {"type": "string"},
                        "title": {"type": "string"},
                        "slides": {
                            "type": "array",
                            "minItems": 1,
                            "items": {
                                "type": "object",
                                "properties": {
                                    "title": {"type": "string"},
                                    "bullets": {"type": "array", "items": {"type": "string"}}
                                },
                                "required": ["title"]
                            }
                        }
                    },
                    "required": ["slides"]
                }
            }
        }),
    ]
}

pub fn execute(
    root: &Path,
    _selected: Option<i64>,
    name: &str,
    args: &Value,
) -> Option<Result<ToolOutcome>> {
    let result = match name {
        "export_xlsx" => export_xlsx(root, args),
        "export_pptx" => export_pptx(root, args),
        _ => return None,
    };
    Some(result)
}

fn default_path(root: &Path, name: &str, extension: &str) -> PathBuf {
    root.join("exports").join(format!("{name}.{extension}"))
}

fn export_xlsx(root: &Path, args: &Value) -> Result<ToolOutcome> {
    let headers: Vec<String> = args
        .get("headers")
        .and_then(Value::as_array)
        .map(|values| values.iter().map(value_text).collect())
        .unwrap_or_default();
    let rows: Vec<Vec<String>> = args
        .get("rows")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .map(|row| {
                    row.as_array()
                        .map(|cells| cells.iter().map(value_text).collect())
                        .unwrap_or_default()
                })
                .collect()
        })
        .unwrap_or_default();
    let (headers, rows) = if headers.is_empty() && rows.is_empty() {
        library_table(root, args)?
    } else {
        (headers, rows)
    };
    if headers.is_empty() {
        bail!("没有可写出的表头；请提供 headers/rows 或选择文献");
    }
    let path = match args.get("path").and_then(Value::as_str) {
        Some(raw) => {
            let path = resolve_allowed_path(root, raw, true)?;
            if path.extension().is_none() {
                path.with_extension("xlsx")
            } else {
                path
            }
        }
        None => default_path(root, "library", "xlsx"),
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut workbook = Workbook::new();
    let sheet_name = args
        .get("sheet_name")
        .and_then(Value::as_str)
        .unwrap_or("Sheet1");
    let worksheet = workbook.add_worksheet();
    worksheet.set_name(sheet_name)?;
    for (column, header) in headers.iter().enumerate() {
        worksheet.write_string(0, column as u16, header)?;
    }
    for (row_index, row) in rows.iter().enumerate() {
        for (column, value) in row.iter().enumerate() {
            worksheet.write_string(row_index as u32 + 1, column as u16, value)?;
        }
    }
    workbook.save(&path).context("保存 xlsx")?;
    Ok(ToolOutcome::ok(
        json!({"path": path.display().to_string(), "rows": rows.len(), "columns": headers.len()}),
        format!("导出 {} 行 Excel", rows.len()),
    ))
}

fn library_table(root: &Path, args: &Value) -> Result<(Vec<String>, Vec<Vec<String>>)> {
    let library = open_library(root)?;
    let mut items: Vec<&crate::data::model::Item> = library.items.iter().collect();
    if let Some(collection_id) = args.get("collection_id").and_then(Value::as_i64) {
        items.retain(|item| item.collection_ids.contains(&collection_id));
    }
    if let Some(ids) = args.get("item_ids").and_then(Value::as_array) {
        let ids: Vec<i64> = ids.iter().filter_map(Value::as_i64).collect();
        items.retain(|item| ids.contains(&item.id));
    }
    let headers = vec![
        "title".into(),
        "authors".into(),
        "year".into(),
        "venue".into(),
        "doi".into(),
        "tags".into(),
        "status".into(),
        "key".into(),
    ];
    let rows = items
        .iter()
        .map(|item| {
            vec![
                item.title.clone(),
                item.creators
                    .iter()
                    .map(|creator| creator.display_name())
                    .collect::<Vec<_>>()
                    .join("; "),
                item.year.map(|year| year.to_string()).unwrap_or_default(),
                item.publication.clone(),
                item.doi.clone(),
                item.tags.join(", "),
                item.status.clone(),
                item.key.clone(),
            ]
        })
        .collect();
    Ok((headers, rows))
}

fn value_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        Value::Number(number) => number.to_string(),
        Value::Bool(boolean) => boolean.to_string(),
        other => serde_json::to_string(other).unwrap_or_default(),
    }
}

// ---------------------------------------------------------------------------
// PPTX

fn export_pptx(root: &Path, args: &Value) -> Result<ToolOutcome> {
    let slides: Vec<(String, Vec<String>)> = args
        .get("slides")
        .and_then(Value::as_array)
        .map(|slides| {
            slides
                .iter()
                .map(|slide| {
                    let title = slide
                        .get("title")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let bullets = slide
                        .get("bullets")
                        .and_then(Value::as_array)
                        .map(|bullets| {
                            bullets
                                .iter()
                                .filter_map(Value::as_str)
                                .map(ToOwned::to_owned)
                                .collect()
                        })
                        .unwrap_or_default();
                    (title, bullets)
                })
                .collect()
        })
        .unwrap_or_default();
    if slides.is_empty() {
        bail!("slides 不能为空");
    }
    let path = match args.get("path").and_then(Value::as_str) {
        Some(raw) => {
            let path = resolve_allowed_path(root, raw, true)?;
            if path.extension().is_none() {
                path.with_extension("pptx")
            } else {
                path
            }
        }
        None => default_path(
            root,
            args.get("title")
                .and_then(Value::as_str)
                .unwrap_or("slides"),
            "pptx",
        ),
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    write_pptx(&path, &slides)?;
    Ok(ToolOutcome::ok(
        json!({"path": path.display().to_string(), "slides": slides.len()}),
        format!("导出 {} 页 PPT", slides.len()),
    ))
}

fn write_pptx(path: &Path, slides: &[(String, Vec<String>)]) -> Result<()> {
    let file = File::create(path).with_context(|| format!("creating {}", path.display()))?;
    let mut zip = ZipWriter::new(file);
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .unix_permissions(0o644);

    let mut content_types = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/ppt/presentation.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"/>
<Override PartName="/ppt/slideMasters/slideMaster1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml"/>
<Override PartName="/ppt/slideLayouts/slideLayout1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml"/>
<Override PartName="/ppt/theme/theme1.xml" ContentType="application/vnd.openxmlformats-officedocument.theme+xml"/>
<Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/>
<Override PartName="/docProps/app.xml" ContentType="application/vnd.openxmlformats-officedocument.extended-properties+xml"/>
"#,
    );
    for index in 1..=slides.len() {
        content_types.push_str(&format!(
            r#"<Override PartName="/ppt/slides/slide{index}.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slide+xml"/>
"#
        ));
    }
    content_types.push_str("</Types>");
    put(&mut zip, &options, "[Content_Types].xml", &content_types)?;

    put(
        &mut zip,
        &options,
        "_rels/.rels",
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="ppt/presentation.xml"/>
<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/>
<Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/extended-properties" Target="docProps/app.xml"/>
</Relationships>"#,
    )?;

    put(
        &mut zip,
        &options,
        "docProps/core.xml",
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">
<dc:title>OpenLiterature export</dc:title><dc:creator>OpenLiterature</dc:creator>
</cp:coreProperties>"#,
    )?;
    put(
        &mut zip,
        &options,
        "docProps/app.xml",
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties" xmlns:vt="http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes">
<Application>OpenLiterature</Application>
</Properties>"#,
    )?;

    let mut presentation = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:presentation xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main">
<p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rId1"/></p:sldMasterIdLst>
<p:sldIdLst>"#,
    );
    for index in 1..=slides.len() {
        presentation.push_str(&format!(
            "<p:sldId id=\"{}\" r:id=\"rId{}\"/>",
            255 + index,
            index + 1
        ));
    }
    presentation.push_str(
        r#"</p:sldIdLst><p:sldSz cx="12192000" cy="6858000"/><p:notesSz cx="6858000" cy="9144000"/></p:presentation>"#,
    );
    put(&mut zip, &options, "ppt/presentation.xml", &presentation)?;

    let mut presentation_rels = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster" Target="slideMasters/slideMaster1.xml"/>
"#,
    );
    for index in 1..=slides.len() {
        presentation_rels.push_str(&format!(
            r#"<Relationship Id="rId{}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide" Target="slides/slide{index}.xml"/>
"#,
            index + 1
        ));
    }
    presentation_rels.push_str("</Relationships>");
    put(
        &mut zip,
        &options,
        "ppt/_rels/presentation.xml.rels",
        &presentation_rels,
    )?;

    put(
        &mut zip,
        &options,
        "ppt/slideMasters/slideMaster1.xml",
        SLIDE_MASTER,
    )?;
    put(
        &mut zip,
        &options,
        "ppt/slideMasters/_rels/slideMaster1.xml.rels",
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout" Target="../slideLayouts/slideLayout1.xml"/>
<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme" Target="../theme/theme1.xml"/>
</Relationships>"#,
    )?;
    put(
        &mut zip,
        &options,
        "ppt/slideLayouts/slideLayout1.xml",
        SLIDE_LAYOUT,
    )?;
    put(
        &mut zip,
        &options,
        "ppt/slideLayouts/_rels/slideLayout1.xml.rels",
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster" Target="../slideMasters/slideMaster1.xml"/>
</Relationships>"#,
    )?;
    put(&mut zip, &options, "ppt/theme/theme1.xml", THEME)?;

    for (index, (title, bullets)) in slides.iter().enumerate() {
        let slide_number = index + 1;
        let slide = slide_xml(title, bullets, slide_number == 1);
        put(
            &mut zip,
            &options,
            &format!("ppt/slides/slide{slide_number}.xml"),
            &slide,
        )?;
        put(
            &mut zip,
            &options,
            &format!("ppt/slides/_rels/slide{slide_number}.xml.rels"),
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"></Relationships>"#,
        )?;
    }
    zip.finish().context("finalizing pptx")?;
    Ok(())
}

fn put<W: Write + std::io::Seek>(
    zip: &mut ZipWriter<W>,
    options: &SimpleFileOptions,
    name: &str,
    content: &str,
) -> Result<()> {
    zip.start_file(name, *options)?;
    zip.write_all(content.as_bytes())?;
    Ok(())
}

fn slide_xml(title: &str, bullets: &[String], cover: bool) -> String {
    let title_size = if cover { 4400 } else { 3200 };
    let body_size = if cover { 2400 } else { 1800 };
    let mut body = String::new();
    if bullets.is_empty() {
        body.push_str(r#"<a:p><a:r><a:rPr lang="zh-CN" sz="1800"/><a:t></a:t></a:r></a:p>"#);
    }
    for bullet in bullets {
        body.push_str(&format!(
            r#"<a:p><a:pPr marL="342900" indent="-342900"><a:buChar char="•"/></a:pPr><a:r><a:rPr lang="zh-CN" sz="{body_size}"/><a:t>{}</a:t></a:r></a:p>"#,
            escape_xml(bullet)
        ));
    }
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:sld xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main">
<p:cSld><p:spTree>
<p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>
<p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr>
<p:sp><p:nvSpPr><p:cNvPr id="2" name="Title"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr>
<p:spPr><a:xfrm><a:off x="609600" y="460000"/><a:ext cx="10972800" cy="900000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:noFill/></p:spPr>
<p:txBody><a:bodyPr wrap="square"><a:normAutofit/></a:bodyPr><a:lstStyle/><a:p><a:r><a:rPr lang="zh-CN" sz="{title_size}" b="1"/><a:t>{}</a:t></a:r></a:p></p:txBody>
</p:sp>
<p:sp><p:nvSpPr><p:cNvPr id="3" name="Body"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr>
<p:spPr><a:xfrm><a:off x="609600" y="1450000"/><a:ext cx="10972800" cy="4800000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:noFill/></p:spPr>
<p:txBody><a:bodyPr wrap="square"><a:normAutofit/></a:bodyPr><a:lstStyle/>{body}</p:txBody>
</p:sp>
</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr>
</p:sld>"#,
        escape_xml(title)
    )
}

fn escape_xml(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            '"' => output.push_str("&quot;"),
            '\'' => output.push_str("&apos;"),
            _ => output.push(character),
        }
    }
    output
}

const SLIDE_MASTER: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:sldMaster xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main">
<p:cSld><p:spTree>
<p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>
<p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr>
</p:spTree></p:cSld>
<p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/>
<p:sldLayoutIdLst><p:sldLayoutId id="2147483649" r:id="rId1"/></p:sldLayoutIdLst>
</p:sldMaster>"#;

const SLIDE_LAYOUT: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:sldLayout xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" type="blank" preserve="1">
<p:cSld name="Blank"><p:spTree>
<p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>
<p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr>
</p:spTree></p:cSld>
<p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr>
</p:sldLayout>"#;

const THEME: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="OpenLiterature">
<a:themeElements>
<a:clrScheme name="OpenLiterature">
<a:dk1><a:srgbClr val="1F2937"/></a:dk1><a:lt1><a:srgbClr val="FFFFFF"/></a:lt1>
<a:dk2><a:srgbClr val="334155"/></a:dk2><a:lt2><a:srgbClr val="F1F5F9"/></a:lt2>
<a:accent1><a:srgbClr val="2563EB"/></a:accent1><a:accent2><a:srgbClr val="0EA5E9"/></a:accent2>
<a:accent3><a:srgbClr val="10B981"/></a:accent3><a:accent4><a:srgbClr val="F59E0B"/></a:accent4>
<a:accent5><a:srgbClr val="EF4444"/></a:accent5><a:accent6><a:srgbClr val="8B5CF6"/></a:accent6>
<a:hlink><a:srgbClr val="2563EB"/></a:hlink><a:folHlink><a:srgbClr val="7C3AED"/></a:folHlink>
</a:clrScheme>
<a:fontScheme name="OpenLiterature"><a:majorFont><a:latin typeface="IBM Plex Sans"/><a:ea typeface=""/><a:cs typeface=""/></a:majorFont><a:minorFont><a:latin typeface="IBM Plex Sans"/><a:ea typeface=""/><a:cs typeface=""/></a:minorFont></a:fontScheme>
<a:fmtScheme name="OpenLiterature">
<a:fillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:fillStyleLst>
<a:lnStyleLst><a:ln w="9525"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln><a:ln w="9525"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln><a:ln w="9525"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln></a:lnStyleLst>
<a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle></a:effectStyleLst>
<a:bgFillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:bgFillStyleLst>
</a:fmtScheme>
</a:themeElements>
</a:theme>"#;
