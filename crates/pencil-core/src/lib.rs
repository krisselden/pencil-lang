//! Pencil's core: `.pen` text to a symbolic IR, styles, and evaluation.
//!
//! The pipeline is `parse` → `compile` (the document's IR) → `style` (resolved
//! style expressions, separate from the IR) → `eval` (the CPU oracle) or `wgsl`
//! (the GPU path). Both evaluation paths implement the same shading, defined in
//! one place each and compared by `pencil check`.

pub mod clock;
pub mod compile;
pub mod compiled;
pub mod diff;
pub mod error;
pub mod eval;
pub mod fast;
pub mod files;
pub mod formula;
pub mod frame;
pub mod inspect;
pub mod ir;
pub mod latex;
pub mod nearest;
pub mod parse;
pub mod place;
pub mod presence;
pub mod range;
pub mod stroke;
pub mod style;
pub mod suggest;
pub mod svg;
pub mod terms;
pub mod trace;
pub mod wgsl;
pub mod zoom;

pub use error::Error;

/// A document compiled against its stylesheets, ready to evaluate or emit.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct Figure {
    pub scene: ir::Scene,
    pub styles: style::Styled,
    /// For each mark, whether it can stop existing. Most can't, and those cost nothing.
    pub conditional: Vec<bool>,
    /// Its systems' last answers. See `eval::Solved`. Panels with the same systems share them.
    /// A cache, so a compiled figure doesn't carry it: `compiled` shares it again on reading.
    #[serde(skip)]
    pub solved: std::sync::Arc<eval::Solved>,
    /// What its last frame worked out that the next may not have to. See `frame::Kept`.
    #[serde(skip)]
    pub kept: std::sync::Arc<frame::Kept>,
}

/// Where one collection's sides are in the frame's data texture.
#[derive(Debug, Clone)]
pub struct Sided {
    pub mark: usize,
    /// Where its count is in `Prepared::values`.
    pub slot: usize,
    /// The texel it starts at.
    pub base: usize,
    /// Texels per instance: `a bx by c`, then what its style reads, four to a texel.
    pub stride: usize,
    /// What its style reads per instance.
    pub names: Vec<String>,
}

impl Figure {
    /// The collections of circles with colored sides, in mark order. Each has a place in the
    /// frame's data texture, and a count in `Prepared::values`, after the presence.
    pub fn sided(&self) -> Vec<Sided> {
        let mut base = 0;
        let mut slot = self.scene.bindings.len() + self.presence_slots().count();
        let mut out = Vec::new();
        for (mark, (m, style)) in self.scene.marks.iter().zip(&self.styles.marks).enumerate() {
            let ir::Form::Many {
                vars,
                lets,
                shape: ir::Shape::Circles { .. } | ir::Shape::Cycles { .. },
            } = &m.form
            else {
                continue;
            };
            if !style.has_sides() {
                continue;
            }
            let mut read = std::collections::HashSet::new();
            for e in style.side_exprs() {
                e.visit_syms(&mut |name| {
                    read.insert(name.to_string());
                });
            }
            let names: Vec<String> = vars
                .iter()
                .map(|(name, _)| name)
                .chain(lets.iter().map(|(name, _)| name))
                .filter(|name| read.contains(*name))
                .cloned()
                .collect();
            let stride = 1 + names.len().div_ceil(4);
            out.push(Sided {
                mark,
                slot,
                base,
                stride,
                names,
            });
            base += stride * frame::MAX_SIDED_CIRCLES;
            slot += 1;
        }
        out
    }

    /// Where the shader finds each conditional mark's presence: mark index, then index
    /// in `Prepared::values`, after the bindings. Labels are drawn off the GPU.
    pub fn presence_slots(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.conditional
            .iter()
            .enumerate()
            .filter(|(i, conditional)| {
                **conditional
                    && !matches!(
                        self.scene.marks[*i].form,
                        ir::Form::Label { .. } | ir::Form::Term { .. }
                    )
            })
            .enumerate()
            .map(|(slot, (i, _))| (i, self.scene.bindings.len() + slot))
    }
}

/// A text, and the name it's found by: a path or a URL. The files it uses are found from there.
#[derive(Clone, Copy, Debug)]
pub struct Source<'a> {
    pub name: &'a str,
    pub text: &'a str,
}

impl<'a> Source<'a> {
    /// Text that isn't in a file, so it has no name to find other files from.
    pub fn text(text: &'a str) -> Self {
        Source { name: "", text }
    }
}

/// A document and its sheets, parsed, with every file they use read in.
#[derive(Debug)]
pub struct Sources {
    /// The sheets in order, then the document, whose own `style` rules come last, as the
    /// `document` layer of SPEC/15.
    layers: Vec<parse::Document>,
    /// Which file each layer's lines came from.
    origins: Vec<files::Origins>,
}

impl Sources {
    /// Parses a document and its sheets, and reads the files they use through `read`. An error
    /// says which sheet and which file it's in.
    pub fn read(doc: Source, sheets: &[Source], read: files::Read) -> Result<Sources, Error> {
        let mut layers = Vec::with_capacity(sheets.len() + 1);
        let mut origins = Vec::with_capacity(sheets.len() + 1);
        // The document first, so its mistakes are the ones reported.
        let (document, origin) = files::load(doc.name, doc.text, read)?;
        for (index, sheet) in sheets.iter().enumerate() {
            let (parsed, origin) =
                files::load(sheet.name, sheet.text, read).map_err(|e| e.in_sheet(index))?;
            layers.push(parsed);
            origins.push(origin);
        }
        layers.push(document);
        origins.push(origin);
        Ok(Sources { layers, origins })
    }

    /// A document and sheets that use no files.
    pub fn of(doc: &str, sheets: &[&str]) -> Result<Sources, Error> {
        let sheets: Vec<Source> = sheets.iter().map(|text| Source::text(text)).collect();
        Sources::read(Source::text(doc), &sheets, &files::none)
    }

    fn document(&self) -> &parse::Document {
        self.layers.last().expect("the document is the last layer")
    }

    /// Says which file an error from compiling is in. Until here its line counts through every
    /// file of its sheet or document.
    fn place(&self, error: Error) -> Error {
        let layer = error.sheet.unwrap_or(self.origins.len() - 1);
        match self.origins.get(layer) {
            Some(origins) => origins.place(error),
            None => error,
        }
    }

    /// Compiles the document as one figure and applies the sheets, later ones overriding
    /// earlier ones.
    pub fn build(&self) -> Result<Figure, Error> {
        self.built().map_err(|e| self.place(e))
    }

    fn built(&self) -> Result<Figure, Error> {
        let mut scene = compile::compile(self.document())?;
        let styles = style::resolve(&scene, &self.layers)?;
        // How big the figure is drawn is the sheet's, and what it shows is the document's.
        let size = |e: &Option<ir::Expr>| {
            e.as_ref()
                .map(|e| compile::constant(e, "a figure's size"))
                .transpose()
        };
        scene.viewport.design_width = size(&styles.panels.width)?;
        scene.viewport.design_height = size(&styles.panels.height)?;
        scene.viewport.em = size(&styles.panels.em)?.unwrap_or(ir::DEFAULT_EM);
        scene.viewport.transition = transition(&styles.panels)?;
        let conditional = presence::conditional_marks(&scene, &styles)?;
        Ok(Figure {
            scene,
            styles,
            conditional,
            solved: Default::default(),
            kept: Default::default(),
        })
    }

    /// Compiles the document with or without panels, against the sheets. A rule that names a
    /// mark has to find it in at least one panel.
    pub fn compose(&self) -> Result<Composition, Error> {
        self.composed().map_err(|e| self.place(e))
    }
}

/// How a panel's view moves, from its sheet's `transition` and `transition_out`, in seconds.
fn transition(style: &style::PanelStyle) -> Result<Option<zoom::Transition>, Error> {
    let seconds = |e: &Option<ir::Expr>, what: &str| match e {
        Some(e) => {
            let seconds = compile::constant(e, what)?;
            match seconds >= 0.0 {
                true => Ok(Some(seconds)),
                false => Err(Error::new(format!("{what} can't take less than no time"))),
            }
        }
        None => Ok(None),
    };
    let out = seconds(&style.transition_out, "a view's `transition_out`")?;
    let Some(longest) = seconds(&style.transition, "a view's `transition`")? else {
        return match out {
            Some(_) => Err(Error::new(
                "`transition_out` is how long a `transition` takes to a wider view, and this sheet has no `transition`",
            )),
            None => Ok(None),
        };
    };
    // No time is no move.
    Ok((longest > 0.0).then_some(zoom::Transition {
        longest,
        out: out.unwrap_or(longest).min(longest),
    }))
}

/// Compile a document and apply stylesheets, later sheets overriding earlier ones.
pub fn build(doc: &str, sheets: &[&str]) -> Result<Figure, Error> {
    Sources::of(doc, sheets)?.build()
}

/// One view of a document, and where it sits, as fractions of the whole: `x y width height`.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct Panel {
    pub id: String,
    pub title: Option<String>,
    /// A formula beside the title.
    pub formula: Option<String>,
    pub figure: Figure,
    pub rect: [f64; 4],
}

/// What a document draws: one view, or several side by side on one canvas.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct Composition {
    pub panels: Vec<Panel>,
    /// The whole thing's design size, for its shape.
    pub size: [f64; 2],
    /// The colors its sheets name, by name, so the page around it can match it. See
    /// [`named_colors`].
    pub colors: Vec<(String, [f64; 3])>,
}

/// Compiles a document with or without panels, against its stylesheets.
pub fn compose(doc: &str, sheets: &[&str]) -> Result<Composition, Error> {
    Sources::of(doc, sheets)?.compose()
}

impl Sources {
    fn composed(&self) -> Result<Composition, Error> {
        let document = self.document();
        let has_panels = document
            .items
            .iter()
            .any(|i| matches!(i, parse::Item::Panel { .. }));
        if !has_panels {
            let figure = self.built()?;
            let view = &figure.scene.viewport;
            let size = match (view.design_width, view.design_height) {
                (Some(w), Some(h)) => [w, h],
                _ => [view.x[1] - view.x[0], view.y[1] - view.y[0]],
            };
            return Ok(Composition {
                panels: vec![Panel {
                    id: String::new(),
                    title: None,
                    formula: None,
                    figure,
                    rect: [0.0, 0.0, 1.0, 1.0],
                }],
                size,
                colors: self.named_colors()?,
            });
        }
        self.panels()
    }

    fn panels(&self) -> Result<Composition, Error> {
        let document = self.document();
        let parsed = &self.layers;
        let scenes = compile::compile_panels(document)?;
        let mut figures = Vec::with_capacity(scenes.len());
        let mut missing: Option<Vec<Error>> = None;
        for panel in scenes {
            let mut unmatched = Vec::new();
            let styles =
                style::resolve_keeping(&panel.scene, Some(&panel.id), parsed, &mut unmatched)?;
            // Only what every panel lacks is a mistake.
            missing = Some(match missing {
                None => unmatched,
                Some(so_far) => so_far
                    .into_iter()
                    .filter(|e| unmatched.contains(e))
                    .collect(),
            });
            let conditional = presence::conditional_marks(&panel.scene, &styles)?;
            figures.push((
                (panel.id, panel.title, panel.formula),
                Figure {
                    scene: panel.scene,
                    styles,
                    conditional,
                    // The same equations and the same params have the same answers.
                    solved: Default::default(),
                    kept: Default::default(),
                },
            ));
            let newest = figures.len() - 1;
            let (first, last) = figures.split_at_mut(newest);
            if let Some(((_, shared), (_, figure))) = first.first().zip(last.first_mut())
                && shared.scene.systems == figure.scene.systems
            {
                figure.solved = shared.solved.clone();
            }
        }
        if let Some(error) = missing.and_then(|m| m.into_iter().next()) {
            return Err(error);
        }

        // Where panels sit and how big each is are the sheet's, and its pad wins over the viewport's.
        let constant = |e: &Option<ir::Expr>| {
            e.as_ref()
                .map(|e| compile::constant(e, "a panel's layout"))
                .transpose()
        };
        let layout = &figures[0].1.styles.panels;
        let columns = (constant(&layout.columns)?.unwrap_or(1.0) as usize).max(1);
        let gap = constant(&layout.gap)?.unwrap_or(0.0);
        let band = constant(&layout.title)?.unwrap_or(0.0);

        // Panels flow in the document's order into `columns`, a row at a time, as a CSS grid's
        // items do. A panel takes `span` columns, and its `width` is each one's, so a column's
        // panels agree on its width, and a row's on its height.
        let mut widths: Vec<Option<(f64, &str, usize)>> = vec![None; columns];
        let mut heights: Vec<(f64, &str)> = Vec::new();
        let mut cells = Vec::with_capacity(figures.len());
        let mut column = 0;
        for ((id, ..), figure) in &figures {
            let style = &figure.styles.panels;
            let (w, h) = (
                constant(&style.width)?.unwrap_or(PANEL_SIZE),
                constant(&style.height)?.unwrap_or(PANEL_SIZE),
            );
            // The sheet has checked that it's a whole number, 1 or more.
            let span = match constant(&style.span)? {
                None => 1,
                Some(s) if s as usize > columns => {
                    return Err(Error::new(format!(
                        "panel `{id}` spans {s} columns, and the figure has {columns}"
                    )));
                }
                Some(s) => s as usize,
            };
            if column + span > columns {
                return Err(Error::new(format!(
                    "panel `{id}` spans {span} columns, and its row has {} left",
                    columns - column
                )));
            }
            for (c, slot) in widths[column..column + span].iter_mut().enumerate() {
                match slot {
                    Some((width, other, spans)) if *width != w => {
                        let why = match span > 1 || *spans > 1 {
                            true => {
                                ". A panel that spans columns needs them to be one width, and its `width` is that"
                            }
                            false => "",
                        };
                        return Err(Error::new(format!(
                            "panels `{other}` and `{id}` share column {}, so they need one `width`, not {width}px and {w}px{why}",
                            column + c + 1
                        )));
                    }
                    Some(_) => {}
                    None => *slot = Some((w, id, span)),
                }
            }
            if column == 0 {
                heights.push((h, id));
            }
            let (height, other) = heights.last().expect("a row");
            if *height != h {
                return Err(Error::new(format!(
                    "panels `{other}` and `{id}` share row {}, so they need one `height`, not {height}px and {h}px",
                    heights.len()
                )));
            }
            cells.push((column, heights.len() - 1, span, w, h));
            column = (column + span) % columns;
        }
        // A column no panel reaches would have no width. Rows fill from the left, so the
        // empty ones are the last.
        if let Some(filled) = widths.iter().position(Option::is_none) {
            return Err(Error::new(format!(
                "`style panels {{ columns: {columns} }}`, and the panels fill {filled}"
            )));
        }
        let widths: Vec<f64> = widths.iter().map(|w| w.map_or(0.0, |(w, ..)| w)).collect();
        let heights: Vec<f64> = heights.iter().map(|(h, _)| *h).collect();
        let total_w = widths.iter().sum::<f64>() + (columns - 1) as f64 * gap;
        let total_h =
            heights.iter().map(|h| h + band).sum::<f64>() + (heights.len() - 1) as f64 * gap;

        for ((_, figure), &(_, _, span, w, h)) in figures.iter_mut().zip(&cells) {
            let style = &figure.styles.panels;
            let (pad, em) = (constant(&style.pad)?, constant(&style.em)?);
            let view = &mut figure.scene.viewport;
            view.design_width = Some(span as f64 * w + (span - 1) as f64 * gap);
            view.design_height = Some(h);
            view.pad = pad.unwrap_or(view.pad);
            view.em = em.unwrap_or(ir::DEFAULT_EM);
            view.transition = transition(style)?;
        }
        compile::fill_outlines(
            figures
                .iter_mut()
                .map(|(names, figure)| (&names.0, &mut figure.scene)),
        )?;

        let panels = figures
            .into_iter()
            .zip(cells)
            .map(|(((id, title, formula), figure), (column, row, ..))| {
                let x: f64 = widths[..column].iter().map(|w| w + gap).sum();
                let y: f64 = heights[..row].iter().map(|h| band + h + gap).sum::<f64>() + band;
                let view = &figure.scene.viewport;
                let (w, h) = (
                    view.design_width.expect("laid out"),
                    view.design_height.expect("laid out"),
                );
                Panel {
                    id,
                    title,
                    formula,
                    figure,
                    rect: [x / total_w, y / total_h, w / total_w, h / total_h],
                }
            })
            .collect();
        Ok(Composition {
            panels,
            size: [total_w, total_h],
            colors: self.named_colors()?,
        })
    }
}

/// A color as CSS writes it.
pub fn css(c: [f64; 3]) -> String {
    format!(
        "rgb({} {} {})",
        (eval::srgb_encode(c[0]) * 255.0).round(),
        (eval::srgb_encode(c[1]) * 255.0).round(),
        (eval::srgb_encode(c[2]) * 255.0).round(),
    )
}

impl Composition {
    /// The moment a still of the figure shows: the document's `poster`, and without one, the
    /// end of its story if its beats have lengths, where everything has arrived, and the start
    /// otherwise.
    pub fn poster(&self) -> frame::Inputs {
        let scene = &self.panels[0].figure.scene;
        let end = match scene.beat_lengths.is_empty() {
            true => 0.0,
            false => scene.duration.unwrap_or(0.0),
        };
        match &scene.poster {
            Some(poster) => frame::Inputs {
                time: poster.time.unwrap_or(end),
                params: poster.params.clone(),
            },
            None => frame::Inputs::at(end),
        }
    }

    /// Every action, once each, as the first panel that has it and which of that panel's it is.
    pub fn actions(&self) -> Vec<(usize, usize)> {
        let mut seen: Vec<&str> = Vec::new();
        let mut out = Vec::new();
        for (panel, p) in self.panels.iter().enumerate() {
            for (k, action) in p.figure.scene.actions.iter().enumerate() {
                if !seen.contains(&action.id.as_str()) {
                    seen.push(&action.id);
                    out.push((panel, k));
                }
            }
        }
        out
    }

    /// What a page needs to know about the figure to lay out around it, before it draws or
    /// without it drawing at all: its shape, its clock, its params and beats, and its colors.
    pub fn info(&self) -> serde_json::Value {
        let figure = &self.panels[0].figure;
        let poster = self.poster();
        let reads: std::collections::HashMap<String, Vec<String>> =
            clock::param_reads(&figure.scene).into_iter().collect();
        serde_json::json!({
            "size": self.size,
            "panels": self.panels.iter().map(|p| serde_json::json!({
                "id": p.id, "title": p.title, "formula": p.formula, "rect": p.rect,
            })).collect::<Vec<_>>(),
            "duration": figure.scene.duration,
            "endless": figure.scene.endless,
            "direction": figure.scene.direction.word(),
            "viewport": {
                "x": figure.scene.viewport.x,
                "y": figure.scene.viewport.y,
                "width": figure.scene.viewport.design_width,
                "height": figure.scene.viewport.design_height,
            },
            "beats": figure.scene.beats,
            "beatLengths": figure.scene.beat_lengths,
            "timeDriven": clock::time_driven(&figure.scene),
            "usesTime": clock::composition_uses_time(self),
            "params": figure.scene.params.iter().zip(&figure.styles.controls).map(|(p, control)| serde_json::json!({
                // The widest its range gets, and the params an end of it follows: a page asks
                // for the range as it stands when it draws one of those.
                "id": p.id, "min": p.range[0], "max": p.range[1], "step": p.step,
                "follows": p.follows(),
                // The other params its binding reads: a reader setting one of them hands it back
                // to its binding.
                "reads": reads.get(&p.id).cloned().unwrap_or_default(),
                "choice": p.choice.as_ref().map(|c| serde_json::json!({ "of": c.of, "options": c.options })),
                // What its control says, as the document writes it, and what the sheets make of
                // that: which kind of control it is, and which parts of it the control says.
                "caption": p.caption,
                "control": {
                    "name": style::control_name(p),
                    "kind": style::control_kind(p, control).word(),
                    "text": control.text.as_deref().unwrap_or(&CONTROL_TEXT).iter().map(|part| part_word(*part)).collect::<Vec<_>>(),
                    // How many decimal places its value is said to, where a sheet says.
                    "digits": control.digits,
                },
            })).collect::<Vec<_>>(),
            // What it says beside itself, in the order it's written: each label with no place.
            // Each frame's words are `readouts`, and how much room each needs is `readout_room`.
            "readouts": figure.scene.marks.iter().filter(|m| frame::is_readout(m)).map(|m| serde_json::json!({
                "id": m.id,
            })).collect::<Vec<_>>(),
            // Each mark a reader can move, in every panel, in the order a page asks about them:
            // which panel it's in, its mark, and the params it sets: one, or two for a point
            // dragged in two dimensions. `view` is there for a panel's view, which a drag
            // anywhere in the panel turns.
            "handles": self.panels.iter().enumerate().flat_map(|(panel, p)| {
                p.figure.scene.handles.iter().map(move |h| {
                    let mut handle = serde_json::json!({
                        "panel": panel, "mark": h.mark, "params": h.params().collect::<Vec<_>>(),
                    });
                    if h.view {
                        handle["view"] = serde_json::json!(true);
                    }
                    handle
                })
            }).collect::<Vec<_>>(),
            // Each button a reader can press, in the order written: what it says, and the params
            // it sets. One written outside every panel is every panel's, and is here once.
            "actions": self.actions().into_iter().map(|(panel, action)| {
                let a = &self.panels[panel].figure.scene.actions[action];
                serde_json::json!({
                    "id": a.id,
                    "caption": a.caption.as_deref().unwrap_or(&a.id),
                    "params": a.sets.iter().map(|(param, _)| param).collect::<Vec<_>>(),
                })
            }).collect::<Vec<_>>(),
            "poster": {
                "time": poster.time,
                "params": poster.params.iter()
                    .map(|(name, value)| (name.clone(), serde_json::Value::from(*value)))
                    .collect::<serde_json::Map<_, _>>(),
            },
            "colors": self.colors.iter()
                .map(|(name, color)| (name.clone(), serde_json::Value::from(css(*color))))
                .collect::<serde_json::Map<_, _>>(),
        })
    }
}

/// What a control says with nothing in its sheets: its caption, or its name, and its value.
const CONTROL_TEXT: [style::TextPart; 2] = [style::TextPart::Caption, style::TextPart::Value];

fn part_word(part: style::TextPart) -> &'static str {
    match part {
        style::TextPart::Caption => "caption",
        style::TextPart::Name => "name",
        style::TextPart::Expr => "expr",
        style::TextPart::Value => "value",
        style::TextPart::Image => "image",
    }
}

/// How many moments of its clock a readout's room is worked out over, with each param at either
/// end of its range.
const ROOM_TIMES: usize = 32;
/// How many of a stepped param's values, or a choice's options, are each tried, at most.
const ROOM_STEPS: usize = 16;
/// How many parts a param's range is cut into otherwise, each place tried.
const ROOM_PLACES: usize = 8;

impl Composition {
    /// What the figure's readouts say at this moment, in the order they're written.
    pub fn readouts(
        &self,
        inputs: &frame::Inputs,
        widths: &dyn terms::TextWidths,
    ) -> Result<Vec<frame::Readout>, Error> {
        frame::readouts(&self.panels[0].figure, inputs, widths, false)
    }

    /// What the readouts say at this moment, as a page sets them: each one's words, and what's laid
    /// out, in ems from the left of its line and the middle of it, as `{ id, text, words, math,
    /// width, height, laid }`.
    pub fn readouts_json(
        &self,
        inputs: &frame::Inputs,
        widths: &dyn terms::TextWidths,
    ) -> Result<serde_json::Value, Error> {
        Ok(self
            .readouts(inputs, widths)?
            .iter()
            .map(readout_json)
            .collect())
    }

    /// How much room each readout needs so that nothing beside it moves as what it says changes,
    /// as `[width, height]` in ems: the most it takes over the moments a reader can reach, which
    /// are tried. They're the poster's moment and the one a build or a page starts at, `asked`,
    /// moments through the clock from it, each param through its range from it, at every step if
    /// it has a few and at nine places otherwise, and every param at its start or its end
    /// together. Every number is written to its `digits`, a whole one too, and each of its digits
    /// is tried as a wide one, since a value between the ones tried has others. A value that only
    /// gets wider between them can still be wider than this, and a page keeps its box, so nothing
    /// beside it moves.
    pub fn readout_room(
        &self,
        widths: &dyn terms::TextWidths,
        asked: Option<&frame::Inputs>,
    ) -> Result<Vec<[f64; 2]>, Error> {
        let figure = &self.panels[0].figure;
        let scene = &figure.scene;
        let count = scene.marks.iter().filter(|m| frame::is_readout(m)).count();
        if count == 0 {
            return Ok(Vec::new());
        }
        let poster = self.poster();
        let base = asked.cloned().unwrap_or_else(|| poster.clone());
        let mut moments = vec![poster, base.clone()];
        if clock::composition_uses_time(self) {
            let length = scene.duration.unwrap_or(LOOP);
            moments.extend((0..=ROOM_TIMES).map(|k| frame::Inputs {
                time: length * k as f64 / ROOM_TIMES as f64,
                params: base.params.clone(),
            }));
        }
        let held = |params: Vec<(String, f64)>| {
            let mut inputs = base.clone();
            for (name, value) in params {
                inputs.params.retain(|(held, _)| *held != name);
                inputs.params.push((name, value));
            }
            inputs
        };
        for param in &scene.params {
            let [lo, hi] = param.range;
            let values: Vec<f64> = match param.step {
                Some(step) if ((hi - lo) / step) < ROOM_STEPS as f64 => {
                    let steps = ((hi - lo) / step + 1e-9).floor() as usize;
                    (0..=steps).map(|k| lo + k as f64 * step).collect()
                }
                // A value between the ends, which has decimals where an end may have none.
                _ => (0..=ROOM_PLACES)
                    .map(|k| lo + (hi - lo) * k as f64 / ROOM_PLACES as f64)
                    .collect(),
            };
            moments.extend(
                values
                    .into_iter()
                    .map(|v| held(vec![(param.id.clone(), v)])),
            );
        }
        for end in [0, 1] {
            moments.push(held(
                scene
                    .params
                    .iter()
                    .map(|p| (p.id.clone(), p.range[end]))
                    .collect(),
            ));
        }
        let mut room = vec![[0.0f64, frame::READOUT_LINE]; count];
        for inputs in &moments {
            let said = match frame::readouts(figure, inputs, widths, true) {
                Ok(said) => said,
                // A moment the figure can't be worked out at isn't one a reader sees.
                Err(_) => continue,
            };
            for (room, readout) in room.iter_mut().zip(&said) {
                let widest = DIGITS
                    .iter()
                    .map(|digit| {
                        let text: String = readout
                            .text
                            .chars()
                            .map(|c| if c.is_ascii_digit() { *digit } else { c })
                            .collect();
                        formula::width(&text, 1.0, readout.font, widths)
                    })
                    .fold(readout.width, f64::max);
                room[0] = room[0].max(widest);
                room[1] = room[1].max(readout.height());
            }
        }
        Ok(room)
    }
}

/// Digits to try each of a readout's digits as, for the widest it can be.
const DIGITS: [char; 3] = ['0', '4', '8'];
/// How long time runs before it loops, for a figure that says no `duration`, as a page has it.
const LOOP: f64 = 10.0;

/// A readout as a page sets it: what it says, and what's laid out, in ems, with each run's top
/// as a page places text from, and its left from the left of the line.
pub fn readout_json(readout: &frame::Readout) -> serde_json::Value {
    let left = readout.width / 2.0;
    let laid = readout.laid.as_ref().map(|laid| {
        let runs: Vec<_> = laid
            .runs
            .iter()
            .map(|run| {
                serde_json::json!({
                    "text": run.text,
                    "x": run.x + left,
                    "top": run.y - (0.5 + formula::BASELINE) * run.size,
                    "size": run.size,
                    "math": run.face == formula::Face::Math,
                    "stretch": run.stretch,
                })
            })
            .collect();
        let rules: Vec<_> = laid
            .rules
            .iter()
            .map(|rule| {
                serde_json::json!({
                    "x": rule.x + left, "y": rule.y,
                    "width": rule.width, "height": rule.height,
                })
            })
            .collect();
        serde_json::json!({ "runs": runs, "rules": rules })
    });
    serde_json::json!({
        "id": readout.id,
        "text": readout.text,
        "words": readout.words(),
        "math": readout.font == style::Font::Math,
        "width": readout.width,
        "height": readout.height(),
        "laid": laid,
    })
}

/// The colors sheets name, for a page to match the figure it holds. Each is what the name
/// means after every sheet, as a figure would draw it.
pub fn named_colors(sheets: &[&str]) -> Result<Vec<(String, [f64; 3])>, Error> {
    Sources::of("", sheets)?.named_colors()
}

impl Sources {
    /// The colors the sheets name. See [`named_colors`].
    pub fn named_colors(&self) -> Result<Vec<(String, [f64; 3])>, Error> {
        let sheets = &self.layers[..self.layers.len() - 1];
        let mut out: Vec<(String, [f64; 3])> = style::sheet_names(sheets)
            .map_err(|e| self.place(e))?
            .into_iter()
            .filter(|(_, e)| style::type_of(e, &[], false) == Ok(style::Ty::Color))
            .map(|(name, e)| Ok((name, eval::color(&e, &eval::Env::new(0.0))?)))
            .collect::<Result<_, Error>>()?;
        out.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(out)
    }
}

/// A panel's frame, and where on the canvas it goes, in device pixels.
#[derive(Debug)]
pub struct PanelFrame {
    pub origin: [u32; 2],
    pub width: u32,
    pub height: u32,
    pub prepared: frame::Prepared,
}

impl Composition {
    /// A panel's place on a canvas of this size, in device pixels: `x y width height`.
    pub fn rect_px(&self, panel: usize, width: u32, height: u32) -> [u32; 4] {
        let [x, y, w, h] = self.panels[panel].rect;
        let (cw, ch) = (width as f64, height as f64);
        let (x0, y0) = ((x * cw).round(), (y * ch).round());
        let (x1, y1) = (((x + w) * cw).round(), ((y + h) * ch).round());
        [
            x0 as u32,
            y0 as u32,
            ((x1 - x0) as u32).max(1),
            ((y1 - y0) as u32).max(1),
        ]
    }

    /// Computes every panel's CPU side. `dpr` is device pixels per CSS pixel, for a figure with
    /// no design width and for the reader's text. `em` is the reader's text size in CSS pixels,
    /// on a page. Without one, as in a video, it's the sheet's, and scales with the figure.
    pub fn prepare(
        &self,
        inputs: &frame::Inputs,
        width: u32,
        height: u32,
        dpr: f64,
        em: Option<f64>,
        widths: &dyn terms::TextWidths,
    ) -> Result<Vec<PanelFrame>, Error> {
        self.prepare_showing(inputs, &[], width, height, dpr, em, widths)
    }

    /// `prepare`, with the window each panel shows where a host has one on its way to the
    /// panel's own: see [`frame::SHOWN_VIEW`].
    #[allow(clippy::too_many_arguments)]
    pub fn prepare_showing(
        &self,
        inputs: &frame::Inputs,
        shown: &[Option<zoom::Window>],
        width: u32,
        height: u32,
        dpr: f64,
        em: Option<f64>,
        widths: &dyn terms::TextWidths,
    ) -> Result<Vec<PanelFrame>, Error> {
        (0..self.panels.len())
            .map(|i| {
                let inputs = &frame::showing(inputs, shown.get(i).copied().flatten());
                let [x, y, w, h] = self.rect_px(i, width, height);
                let figure = &self.panels[i].figure;
                let scale = frame::design_scale(figure, w).unwrap_or(dpr);
                let em = match em {
                    Some(css) => css * dpr,
                    None => figure.scene.viewport.em * scale,
                };
                Ok(PanelFrame {
                    origin: [x, y],
                    width: w,
                    height: h,
                    prepared: frame::prepare_with(figure, inputs, w, h, scale, em, widths)?,
                })
            })
            .collect()
    }

    /// The whole canvas from the CPU oracle, as RGBA8 premultiplied, as the GPU draws it: each
    /// panel where it sits, and clear around them. Labels aren't included.
    pub fn rgba(&self, inputs: &frame::Inputs, width: u32, height: u32) -> Result<Vec<u8>, Error> {
        let mut canvas = vec![0u8; (width * height * 4) as usize];
        for (i, panel) in self.panels.iter().enumerate() {
            let [x, y, w, h] = self.rect_px(i, width, height);
            let drawn = eval::Frame::new(&panel.figure, inputs, w, h)?.rgba()?;
            for (row, line) in drawn.chunks_exact(w as usize * 4).enumerate() {
                let at = ((y as usize + row) * width as usize + x as usize) * 4;
                if let Some(to) = canvas.get_mut(at..at + line.len()) {
                    to.copy_from_slice(line);
                }
            }
        }
        Ok(canvas)
    }

    /// Every label on the canvas, in its device pixels, with each panel's title. A title sits
    /// at the panel's left, so it needs real text widths.
    pub fn labels(
        &self,
        frames: &[PanelFrame],
        inputs: &frame::Inputs,
        widths: &dyn terms::TextWidths,
    ) -> Result<Vec<frame::Label>, Error> {
        let mut out = Vec::new();
        self.captions(frames, inputs, widths, &mut out)?;
        for (panel, frame) in self.panels.iter().zip(frames) {
            let (ox, oy) = (frame.origin[0] as f64, frame.origin[1] as f64);
            if panel.title.is_some() || panel.formula.is_some() {
                let seen = frame.prepared.seen(inputs);
                let mut env = eval::frame_env(&panel.figure, &seen)?;
                frame.prepared.units(&mut env);
                let styles = &panel.figure.styles;
                let size = frame::length_or(&styles.title_size, TITLE_SIZE, &env)?;
                let y = oy - size * 0.75;
                let mut x = ox;
                // What a sheet gave `fill: none` isn't drawn, and takes no room.
                let parts = [
                    (&panel.title, "title", style::Font::Sans, &styles.title_fill),
                    (
                        &panel.formula,
                        "formula",
                        style::Font::Math,
                        &styles.formula_fill,
                    ),
                ];
                let hidden = [styles.no_title_fill, styles.no_formula_fill];
                for ((text, part, font, fill), hidden) in parts.into_iter().zip(hidden) {
                    let Some(text) = text.as_ref().filter(|_| !hidden) else {
                        continue;
                    };
                    let wide = formula::width(text, size, font, widths);
                    let at = [x + wide / 2.0, y];
                    out.push(frame::Label {
                        id: format!("{}/{part}", panel.id),
                        laid: formula::lay(text, size, font, widths),
                        text: text.clone(),
                        x: at[0],
                        y: at[1],
                        size,
                        color: match fill {
                            Some(c) => eval::color(c, &env)?,
                            None => [0.0; 3],
                        },
                        halo: 0.0,
                        opacity: 1.0,
                        font,
                        anchor: at,
                        place: style::Place::Fixed,
                        toward: [0.0; 2],
                        gap: 0.0,
                        leader: None,
                    });
                    x += wide + size * 0.6;
                }
            }
            for label in &frame.prepared.labels {
                let mut label = label.clone();
                if !panel.id.is_empty() {
                    label.id = format!("{}/{}", panel.id, label.id);
                }
                label.x += ox;
                label.y += oy;
                label.anchor = [label.anchor[0] + ox, label.anchor[1] + oy];
                out.push(label);
            }
        }
        Ok(out)
    }
}

impl Composition {
    /// The beat's caption, centered along the bottom of the canvas, when a sheet asks for it.
    /// As a beat with a new caption starts to move, the old one fades out and then the new one
    /// fades in, each over a fifth of a second, or less if the move is short. A beat with the
    /// caption before it keeps it, without fading.
    fn captions(
        &self,
        frames: &[PanelFrame],
        inputs: &frame::Inputs,
        widths: &dyn terms::TextWidths,
        out: &mut Vec<frame::Label>,
    ) -> Result<(), Error> {
        let (Some(panel), Some(first)) = (self.panels.first(), frames.first()) else {
            return Ok(());
        };
        let figure = &panel.figure;
        // With `fill: none`, a sheet asked for no captions after all.
        let Some(style) = figure.styles.caption.as_ref().filter(|c| !c.no_fill) else {
            return Ok(());
        };
        let beats = &figure.scene.beats;
        if beats.is_empty() {
            return Ok(());
        }
        let seen = first.prepared.seen(inputs);
        let mut env = eval::frame_env(figure, &seen)?;
        first.prepared.units(&mut env);
        let beat = eval::real(&ir::Expr::sym(compile::BEAT_PARAM), &env)?;
        let size = frame::length_or(&style.size, CAPTION_SIZE, &env)?;
        let halo = frame::length_or(&style.halo, 0.0, &env)?;
        let distance = frame::length_or(&style.distance, CAPTION_DISTANCE, &env)?;
        let color = match &style.fill {
            Some(c) => eval::color(c, &env)?,
            None => [0.0; 3],
        };
        let width = frames
            .iter()
            .map(|f| f.origin[0] as f64 + f.width as f64)
            .fold(0.0, f64::max);
        let height = frames
            .iter()
            .map(|f| f.origin[1] as f64 + f.height as f64)
            .fold(0.0, f64::max);
        let at = [width / 2.0, height - distance];
        // Runs of beats that share a caption, each from its first beat to the next run's.
        let mut start = 0;
        while start < beats.len() {
            let mut end = start + 1;
            while end < beats.len() && beats[end] == beats[start] {
                end += 1;
            }
            let lengths = &figure.scene.beat_lengths;
            // How far into beat k's move, in fifths of a second.
            let into = |k: usize| {
                let length = lengths.get(k).copied().unwrap_or(1.0).max(1e-9);
                let fade = CAPTION_FADE.min(length / 2.0);
                (beat - k as f64) * length / fade
            };
            let coming = (into(start) - 1.0).clamp(0.0, 1.0);
            let going = if end < beats.len() {
                1.0 - into(end).clamp(0.0, 1.0)
            } else {
                1.0
            };
            // The first caption has nothing to wait for.
            let coming = if start == 0 {
                into(0).clamp(0.0, 1.0)
            } else {
                coming
            };
            let opacity = coming * going;
            // Rounding can leave a caption a hair above nothing, as one fade hands over to the next.
            if opacity > 1e-9 && !beats[start].is_empty() {
                out.push(frame::Label {
                    id: format!("caption/{start}"),
                    laid: formula::lay(&beats[start], size, style.font, widths),
                    text: beats[start].clone(),
                    x: at[0],
                    y: at[1],
                    size,
                    color,
                    halo,
                    opacity,
                    font: style.font,
                    anchor: at,
                    place: style::Place::Fixed,
                    toward: [0.0; 2],
                    gap: 0.0,
                    leader: None,
                });
            }
            start = end;
        }
        Ok(())
    }
}

const TITLE_SIZE: f64 = 14.0;
const CAPTION_SIZE: f64 = 18.0;
const CAPTION_DISTANCE: f64 = 28.0;
/// How long a caption takes to fade out, and the next to fade in, in seconds.
const CAPTION_FADE: f64 = 0.2;
/// A panel's width and height until a sheet says otherwise, so a document draws on its own.
const PANEL_SIZE: f64 = 400.0;
