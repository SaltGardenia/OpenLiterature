//! Split reading page: the PDF on the left and the rendered Markdown note on
//! the right.
//!
//! Each pane is a normal workspace in its own presentation mode. The PDF keeps
//! its navigation and annotation tools; the note pane is read-only and starts
//! directly in the rendered view, so both sides always describe the same paper.

use std::path::PathBuf;

use gpui::{
    Context, Entity, EventEmitter, IntoElement, Render, Subscription, Window, div, prelude::*, px,
    rgb,
};

use crate::{
    data::model::Item,
    theme,
    ui::{
        note_workspace::{NoteEvent, NoteWorkspace},
        pdf_workspace::{PdfEvent, PdfWorkspace},
    },
};

#[derive(Clone, Debug)]
pub enum ReadingEvent {
    Closed,
    SelectionChanged {
        text: Option<String>,
        page: Option<usize>,
        title: String,
        path: PathBuf,
    },
    AskAi {
        text: String,
        page: usize,
        title: String,
        path: PathBuf,
    },
    OpenTranslateSettings,
    NoteSaved {
        item_id: i64,
        note_path: PathBuf,
        markdown: String,
    },
    NoteError(String),
}

impl EventEmitter<ReadingEvent> for ReadingWorkspace {}

pub struct ReadingWorkspace {
    pdf: Entity<PdfWorkspace>,
    note: Entity<NoteWorkspace>,
    _pdf_subscription: Subscription,
    _note_subscription: Subscription,
}

impl ReadingWorkspace {
    pub fn new(
        item: &Item,
        pdf_path: PathBuf,
        note_path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let pdf = cx.new(|cx| PdfWorkspace::new_reading(item, pdf_path, window, cx));
        Self::with_pdf(item, pdf, note_path, window, cx)
    }

    /// Build the page around a PDF reader that was already open in a tab. The
    /// reader keeps its page, zoom and in-memory annotations, so there is only
    /// ever one PDF state for a given paper.
    pub fn with_pdf(
        item: &Item,
        pdf: Entity<PdfWorkspace>,
        note_path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let note = cx.new(|cx| NoteWorkspace::new_reading(item, note_path, window, cx));
        let pdf_subscription = cx.subscribe(&pdf, |_, _, event: &PdfEvent, cx| match event {
            PdfEvent::Closed => cx.emit(ReadingEvent::Closed),
            PdfEvent::OpenReadingMode => {}
            PdfEvent::SelectionChanged {
                text,
                page,
                title,
                path,
            } => cx.emit(ReadingEvent::SelectionChanged {
                text: text.clone(),
                page: *page,
                title: title.clone(),
                path: path.clone(),
            }),
            PdfEvent::AskAi {
                text,
                page,
                title,
                path,
            } => cx.emit(ReadingEvent::AskAi {
                text: text.clone(),
                page: *page,
                title: title.clone(),
                path: path.clone(),
            }),
            PdfEvent::OpenTranslateSettings => cx.emit(ReadingEvent::OpenTranslateSettings),
        });
        let note_subscription = cx.subscribe(&note, |_, _, event: &NoteEvent, cx| match event {
            NoteEvent::Saved {
                item_id,
                note_path,
                markdown,
            } => cx.emit(ReadingEvent::NoteSaved {
                item_id: *item_id,
                note_path: note_path.clone(),
                markdown: markdown.clone(),
            }),
            NoteEvent::Error(error) => cx.emit(ReadingEvent::NoteError(error.clone())),
            NoteEvent::Closed | NoteEvent::OpenReadingMode => {}
        });
        Self {
            pdf,
            note,
            _pdf_subscription: pdf_subscription,
            _note_subscription: note_subscription,
        }
    }

    /// The note pane, so the app can flush it when the window closes.
    pub fn note(&self) -> &Entity<NoteWorkspace> {
        &self.note
    }

    /// Refresh the Markdown pane when the reading tab is activated again.
    pub fn reload_note(&mut self, cx: &mut Context<Self>) {
        let note = self.note.clone();
        note.update(cx, |note, cx| note.reload(cx));
    }
}

impl Render for ReadingWorkspace {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .bg(rgb(theme::colors().bg))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .h_full()
                    .border_r_1()
                    .border_color(rgb(theme::colors().border))
                    .child(self.pdf.clone()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .h_full()
                    .child(self.note.clone()),
            )
    }
}
