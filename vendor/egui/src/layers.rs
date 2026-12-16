//! Handles paint layers, i.e. how things
//! are sometimes painted behind or in front of other things.

use crate::{Id, IdMap, Rect, epaint};
use epaint::{ClippedShape, Shape, emath::TSTransform};

/// Different layer categories
#[derive(Clone, Copy, Debug, Hash, Eq, PartialEq, Ord, PartialOrd)]
#[cfg_attr(feature = "serde", derive(serde::Deserialize, serde::Serialize))]
pub enum Order {
    /// Painted behind all floating windows
    Background,

    /// Normal moveable windows that you reorder by click
    Middle,

    /// Popups, menus etc that should always be painted on top of windows
    /// Foreground objects can also have tooltips
    Foreground,

    /// Things floating on top of everything else, like tooltips.
    /// You cannot interact with these.
    Tooltip,

    /// Debug layer, always painted last / on top
    Debug,
}

impl Order {
    const COUNT: usize = 5;
    const ALL: [Self; Self::COUNT] = [
        Self::Background,
        Self::Middle,
        Self::Foreground,
        Self::Tooltip,
        Self::Debug,
    ];
    pub const TOP: Self = Self::Debug;

    #[inline(always)]
    pub fn allow_interaction(&self) -> bool {
        match self {
            Self::Background | Self::Middle | Self::Foreground | Self::Tooltip | Self::Debug => {
                true
            }
        }
    }

    /// Short and readable summary
    pub fn short_debug_format(&self) -> &'static str {
        match self {
            Self::Background => "backg",
            Self::Middle => "middl",
            Self::Foreground => "foreg",
            Self::Tooltip => "toolt",
            Self::Debug => "debug",
        }
    }
}

/// An identifier for a paint layer.
/// Also acts as an identifier for [`crate::Area`]:s.
#[derive(Clone, Copy, Hash, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Deserialize, serde::Serialize))]
pub struct LayerId {
    pub order: Order,
    pub id: Id,
}

impl LayerId {
    pub fn new(order: Order, id: Id) -> Self {
        Self { order, id }
    }

    pub fn debug() -> Self {
        Self {
            order: Order::Debug,
            id: Id::unique("debug"),
        }
    }

    pub fn background() -> Self {
        Self {
            order: Order::Background,
            id: Id::unique("background"),
        }
    }

    /// Short and readable summary
    pub fn short_debug_format(&self) -> String {
        format!(
            "{} {}",
            self.order.short_debug_format(),
            self.id.short_debug_format()
        )
    }
}

impl core::fmt::Debug for LayerId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let Self { order, id } = self;
        write!(f, "LayerId {{ {order:?} {id:?} }}")
    }
}

/// A unique identifier of a specific [`Shape`] in a [`PaintList`].

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShapeIdx(pub usize);

/// A list of [`Shape`]s paired with a clip rectangle.
#[derive(Clone, Default)]
pub struct PaintList(Vec<ClippedShape>);

impl PaintList {
    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn next_idx(&self) -> ShapeIdx {
        ShapeIdx(self.0.len())
    }

    /// Returns the index of the new [`Shape`] that can be used with `PaintList::set`.
    #[inline(always)]
    pub fn add(&mut self, clip_rect: Rect, shape: Shape) -> ShapeIdx {
        let idx = self.next_idx();
        self.0.push(ClippedShape::new(clip_rect, shape));
        idx
    }

    pub fn extend<I: IntoIterator<Item = Shape>>(&mut self, clip_rect: Rect, shapes: I) {
        self.0.extend(
            shapes
                .into_iter()
                .map(|shape| ClippedShape::new(clip_rect, shape)),
        );
    }

    /// Modify an existing [`Shape`].
    ///
    /// Sometimes you want to paint a frame behind some contents, but don't know how large the frame needs to be
    /// until the contents have been added, and therefor also painted to the [`PaintList`].
    ///
    /// The solution is to allocate a [`Shape`] using `let idx = paint_list.add(cr, Shape::Noop);`
    /// and then later setting it using `paint_list.set(idx, cr, frame);`.
    #[inline(always)]
    pub fn set(&mut self, idx: ShapeIdx, clip_rect: Rect, shape: Shape) {
        if self.0.len() <= idx.0 {
            log::warn!("Index {} is out of bounds for PaintList", idx.0);
            return;
        }

        self.0[idx.0] = ClippedShape::new(clip_rect, shape);
    }

    /// Set the given shape to be empty (a `Shape::Noop`).
    #[inline(always)]
    pub fn reset_shape(&mut self, idx: ShapeIdx) {
        self.0[idx.0].shape = Shape::Noop;
    }

    /// Mutate the shape at the given index, if any.
    pub fn mutate_shape(&mut self, idx: ShapeIdx, f: impl FnOnce(&mut ClippedShape)) {
        self.0.get_mut(idx.0).map(f);
    }

    /// Transform each [`Shape`] and clip rectangle by this much, in-place
    pub fn transform(&mut self, transform: TSTransform) {
        let end = self.next_idx();
        self.transform_range(ShapeIdx(0), end, transform);
    }

    /// Transform each [`Shape`] and clip rectangle in range by this much, in-place
    pub fn transform_range(&mut self, start: ShapeIdx, end: ShapeIdx, transform: TSTransform) {
        for clipped_shape in &mut self.0[start.0..end.0] {
            clipped_shape.transform(transform);
        }
    }

    /// Transform each [`Shape`] and clip rectangle by this much, in-place, but only after the
    /// shapes have been tessellated and snapped to the pixel grid.
    ///
    /// See [`ClippedShape::transform_after_tessellation`] for which of the two you want.
    pub fn transform_after_rounding(&mut self, transform: TSTransform) {
        let end = self.next_idx();
        self.transform_after_rounding_range(ShapeIdx(0), end, transform);
    }

    /// Transform each [`Shape`] and clip rectangle in range by this much, in-place, but only
    /// after the shapes have been tessellated and snapped to the pixel grid.
    ///
    /// See [`ClippedShape::transform_after_tessellation`] for which of the two you want.
    pub fn transform_after_rounding_range(
        &mut self,
        start: ShapeIdx,
        end: ShapeIdx,
        transform: TSTransform,
    ) {
        for clipped_shape in &mut self.0[start.0..end.0] {
            clipped_shape.clip_rect = transform.mul_rect(clipped_shape.clip_rect);
            clipped_shape.transform_after_tessellation =
                transform * clipped_shape.transform_after_tessellation;
        }
    }

    /// [tv patch] `transform_after_rounding_range`와 같되 글자는 건드리지 않는다. 글자 그림을 키우면
    /// 다시 표본을 뽑아 거칠어지고, 픽셀 단위로 옮기면 배경과 따로 튄다.
    pub fn transform_after_rounding_keep_text(
        &mut self,
        start: ShapeIdx,
        end: ShapeIdx,
        transform: TSTransform,
    ) {
        fn has_text(shape: &Shape) -> bool {
            match shape {
                Shape::Text(_) => true,
                Shape::Vec(shapes) => shapes.iter().any(has_text),
                _ => false,
            }
        }
        for clipped_shape in &mut self.0[start.0..end.0] {
            if has_text(&clipped_shape.shape) {
                continue;
            }
            clipped_shape.clip_rect = transform.mul_rect(clipped_shape.clip_rect);
            clipped_shape.transform_after_tessellation =
                transform * clipped_shape.transform_after_tessellation;
        }
    }

    /// [tv patch] 범위 안의 글자 그림(맨 위 층만)과 그 자리를 돌려준다.
    pub(crate) fn texts_in(&self, start: ShapeIdx, end: ShapeIdx) -> Vec<(usize, std::sync::Arc<epaint::Galley>)> {
        (start.0..end.0)
            .filter_map(|i| match &self.0[i].shape {
                Shape::Text(text) => Some((i, text.galley.clone())),
                _ => None,
            })
            .collect()
    }

    /// [tv patch] 범위를 변환하되 글자는 키운 크기로 다시 짠 `texts`로 바꿔 또렷하게 둔다.
    /// 글자 그림을 늘리면 거칠어지므로, 글자는 중심만 변환을 따라가고 크기는 새로 짠 것을 쓴다.
    pub(crate) fn transform_with_new_text(
        &mut self,
        start: ShapeIdx,
        end: ShapeIdx,
        transform: TSTransform,
        texts: &[(usize, std::sync::Arc<epaint::Galley>)],
        relative: f32,
    ) {
        for i in start.0..end.0 {
            let clipped = &mut self.0[i];
            clipped.clip_rect = transform.mul_rect(clipped.clip_rect);
            if let Shape::Text(text) = &mut clipped.shape {
                if let Some((_, fresh)) = texts.iter().find(|(at, _)| *at == i) {
                    let center = transform * (text.pos + text.galley.rect.center().to_vec2());
                    text.pos = center - fresh.rect.center().to_vec2();
                    text.galley = fresh.clone();
                    // 다시 짠 크기와 지금 크기의 차이만 그림을 늘리고 줄여 맞춘다
                    if (relative - 1.0).abs() > 1e-4 {
                        let about = TSTransform::new(center.to_vec2() * (1.0 - relative), relative);
                        clipped.transform_after_tessellation = about * clipped.transform_after_tessellation;
                    }
                    continue;
                }
            }
            clipped.transform_after_tessellation = transform * clipped.transform_after_tessellation;
        }
    }

    /// [tv patch] 모든 모양을 옅게 하고 옮긴다. 화면 전체를 덮는 어둠은 옮기지 않는다
    pub(crate) fn fade(&mut self, opacity: f32, by: crate::Vec2) {
        for (index, clipped) in self.0.iter_mut().enumerate() {
            crate::epaint::shape_transform::adjust_colors(&mut clipped.shape, move |color| {
                if *color != crate::Color32::PLACEHOLDER {
                    *color = color.gamma_multiply(opacity);
                }
            });
            if index > 0 {
                clipped.shape.translate(by);
            }
        }
    }

    /// Read-only access to all held shapes.
    pub fn all_entries(&self) -> impl ExactSizeIterator<Item = &ClippedShape> {
        self.0.iter()
    }
}

/// This is where painted [`Shape`]s end up during a frame.
#[derive(Clone, Default)]
pub struct GraphicLayers([IdMap<PaintList>; Order::COUNT]);

impl GraphicLayers {
    /// Get or insert the [`PaintList`] for the given [`LayerId`].
    pub fn entry(&mut self, layer_id: LayerId) -> &mut PaintList {
        self.0[layer_id.order as usize]
            .entry(layer_id.id)
            .or_default()
    }

    /// Get the [`PaintList`] for the given [`LayerId`].
    pub fn get(&self, layer_id: LayerId) -> Option<&PaintList> {
        self.0[layer_id.order as usize].get(&layer_id.id)
    }

    /// Get the [`PaintList`] for the given [`LayerId`].
    pub fn get_mut(&mut self, layer_id: LayerId) -> Option<&mut PaintList> {
        self.0[layer_id.order as usize].get_mut(&layer_id.id)
    }

    pub fn drain(
        &mut self,
        area_order: &[LayerId],
        to_global: &ahash::HashMap<LayerId, TSTransform>,
    ) -> Vec<ClippedShape> {
        profiling::function_scope!();

        let mut all_shapes: Vec<_> = Default::default();

        for &order in &Order::ALL {
            let order_map = &mut self.0[order as usize];

            // If a layer is empty at the start of the frame
            // then nobody has added to it, and it is old and defunct.
            // Free it to save memory:
            order_map.retain(|_, list| !list.is_empty());

            // First do the layers part of area_order:
            for layer_id in area_order {
                if layer_id.order == order
                    && let Some(list) = order_map.get_mut(&layer_id.id)
                {
                    if let Some(to_global) = to_global.get(layer_id) {
                        for clipped_shape in &mut list.0 {
                            clipped_shape.transform(*to_global);
                        }
                    }
                    all_shapes.append(&mut list.0);
                }
            }

            // Also draw areas that are missing in `area_order`:
            // NOTE: We don't think we end up here in normal situations.
            // This is just a safety net in case we have some bug somewhere.
            #[expect(clippy::iter_over_hash_type)]
            for (id, list) in order_map {
                let layer_id = LayerId::new(order, *id);

                if let Some(to_global) = to_global.get(&layer_id) {
                    for clipped_shape in &mut list.0 {
                        clipped_shape.transform(*to_global);
                    }
                }

                all_shapes.append(&mut list.0);
            }
        }

        all_shapes
    }
}
