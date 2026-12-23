//! Dragging a stacked item of a list to another place (such as metric lanes on
//! the History page). The dragged item follows the pointer, drawn by its list
//! over the others while its place stays as a tinted slot; the others make
//! room at once and glide there (`flip`). Nothing is saved until released.
use super::flip::Flips;
use gpui_kit::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

/// How a list lays its items out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Flow {
    /// Top to bottom, `gap` apart.
    Stack { gap: f32 },
}

/// An item being dragged.
#[derive(Clone, Debug)]
pub(super) struct Lift {
    pub list: String,
    pub part: String,
    pub key: String,
    pub flow: Flow,
    /// The items' order as the drag has arranged it, and as it was.
    pub order: Vec<String>,
    pub initial: Vec<String>,
    /// The pointer when it took the item, and now, in the window.
    pub grab: Point<Pixels>,
    pub pointer: Point<Pixels>,
    /// Where the item was drawn when taken.
    pub start: Bounds<Pixels>,
}

impl Lift {
    /// Where the item is drawn: where it was taken, moved as far as the
    /// pointer has.
    pub fn origin(&self) -> Point<Pixels> {
        self.start.origin + (self.pointer - self.grab)
    }

    /// The order it was let go in, when that differs from the one it began in.
    pub fn moved(&self) -> Option<&[String]> {
        (self.order != self.initial).then_some(self.order.as_slice())
    }
}

type Drawn = Rc<RefCell<HashMap<(String, String, String), Bounds<Pixels>>>>;

/// The lists of a view that can be arranged by dragging: the item dragged,
/// where the items were last drawn, and those gliding to new places.
#[derive(Default)]
pub(super) struct Reorder {
    lift: RefCell<Option<Lift>>,
    pressed: Cell<Option<Point<Pixels>>>,
    drawn: Drawn,
    x: Flips,
    y: Flips,
}

impl Reorder {
    /// Notes where an item of `list` (or with `key` empty, the part that
    /// holds them) is drawn: for a canvas laid over it.
    pub fn recorder(
        &self,
        list: &str,
        part: &str,
        key: &str,
    ) -> impl Fn(Bounds<Pixels>, &mut Window, &mut App) + 'static {
        let drawn = self.drawn.clone();
        let at = (list.to_owned(), part.to_owned(), key.to_owned());
        move |bounds, _, _| {
            drawn.borrow_mut().insert(at.clone(), bounds);
        }
    }

    /// Notes where an item (or with `key` empty, a part) is drawn.
    #[cfg(test)]
    pub fn note(&self, list: &str, part: &str, key: &str, bounds: Bounds<Pixels>) {
        self.drawn
            .borrow_mut()
            .insert((list.to_owned(), part.to_owned(), key.to_owned()), bounds);
    }

    /// Where an item (or with `key` empty, a part) was last drawn.
    pub fn bounds(&self, list: &str, part: &str, key: &str) -> Option<Bounds<Pixels>> {
        self.drawn
            .borrow()
            .get(&(list.to_owned(), part.to_owned(), key.to_owned()))
            .copied()
    }

    /// The item dragged, when it is of `list` or of a list whose name
    /// begins with `list` and `/`.
    pub fn lifted(&self, list: &str) -> Option<Lift> {
        self.lift
            .borrow()
            .as_ref()
            .filter(|lift| of_list(&lift.list, list))
            .cloned()
    }

    /// The button went down at `at` on an item that can be dragged.
    pub fn press(&self, at: Point<Pixels>) {
        self.pressed.set(Some(at));
    }

    #[cfg(test)]
    pub fn dragging(&self) -> bool {
        self.lift.borrow().is_some()
    }

    /// Takes `key` of `list`, its items in `order`, pressed where the
    /// button went down (`press`) and now under the pointer at `pointer`.
    /// False when it was not drawn yet.
    pub fn take(
        &self,
        list: &str,
        part: &str,
        key: &str,
        flow: Flow,
        order: Vec<String>,
        pointer: Point<Pixels>,
    ) -> bool {
        let Some(start) = self.bounds(list, part, key) else {
            return false;
        };
        let grab = self.pressed.take().unwrap_or(pointer);
        *self.lift.borrow_mut() = Some(Lift {
            list: list.to_owned(),
            part: part.to_owned(),
            key: key.to_owned(),
            flow,
            initial: order.clone(),
            order,
            grab,
            pointer,
            start,
        });
        true
    }

    /// Follows the pointer at `pointer`: the dragged item takes the place
    /// it has come to and the items it passed glide to theirs. True when
    /// the order changed.
    pub fn follow(&self, pointer: Point<Pixels>, animate: bool, now: Instant) -> bool {
        let Some(mut lift) = self.lift.borrow().clone() else {
            return false;
        };
        lift.pointer = pointer;
        let before = lift.order.clone();
        match lift.flow {
            Flow::Stack { .. } => {
                for _ in 0..lift.order.len() {
                    let places = self.places(&lift, &lift.order);
                    let Some(height) = places.get(&lift.key).map(|place| place.size.height) else {
                        break;
                    };
                    let middle = f32::from(lift.origin().y + height / 2.);
                    let middles = places
                        .iter()
                        .filter(|(key, _)| **key != lift.key)
                        .map(|(key, place)| (key.clone(), f32::from(place.center().y)))
                        .collect::<HashMap<_, _>>();
                    let Some(order) = stepped(&lift.order, &lift.key, middle, &middles) else {
                        break;
                    };
                    lift.order = order;
                }
            }
        }
        let changed = lift.order != before;
        if changed && animate {
            let (old, new) = (self.places(&lift, &before), self.places(&lift, &lift.order));
            for (key, place) in &new {
                if let Some(was) = old.get(key) {
                    self.glide(&shared(&lift.list, key), place.origin - was.origin, now);
                }
            }
        }
        *self.lift.borrow_mut() = Some(lift);
        changed
    }

    /// Lets go of the dragged item: it glides from under the pointer into
    /// its place. Returns the drag, with the order it arranged.
    pub fn release(&self, animate: bool, now: Instant) -> Option<Lift> {
        let lift = self.lift.borrow_mut().take()?;
        if animate && let Some(place) = self.places(&lift, &lift.order).get(&lift.key) {
            let flip = shared(&lift.list, &lift.key);
            let running = point(px(self.x.offset(&flip, now)), px(self.y.offset(&flip, now)));
            let by = place.origin - lift.origin() + running;
            self.glide(&own(&lift.list, &lift.part, &lift.key), by, now);
        }
        Some(lift)
    }

    fn glide(&self, flip: &str, by: Point<Pixels>, now: Instant) {
        if by.x != px(0.) {
            self.x.moved(flip, f32::from(by.x), now);
        }
        if by.y != px(0.) {
            self.y.moved(flip, f32::from(by.y), now);
        }
    }

    /// How far from its place `key` of `list` is drawn in `part` while it glides.
    pub fn offset(&self, list: &str, part: &str, key: &str, now: Instant) -> Point<Pixels> {
        let (all, one) = (shared(list, key), own(list, part, key));
        point(
            px(self.x.offset(&all, now) + self.x.offset(&one, now)),
            px(self.y.offset(&all, now) + self.y.offset(&one, now)),
        )
    }

    /// Whether anything still glides: frames to draw.
    pub fn moving(&self, now: Instant) -> bool {
        let x = self.x.active(now);
        let y = self.y.active(now);
        x || y
    }

    fn places(&self, lift: &Lift, order: &[String]) -> HashMap<String, Bounds<Pixels>> {
        let Some(part) = self.bounds(&lift.list, &lift.part, "") else {
            return HashMap::new();
        };
        let drawn = order
            .iter()
            .filter_map(|key| {
                self.bounds(&lift.list, &lift.part, key)
                    .map(|bounds| (key.clone(), bounds))
            })
            .collect::<Vec<_>>();
        let mut places = HashMap::new();
        match lift.flow {
            Flow::Stack { gap } => {
                let mut y = part.origin.y;
                for (key, bounds) in drawn {
                    places.insert(
                        key,
                        Bounds {
                            origin: point(bounds.origin.x, y),
                            size: bounds.size,
                        },
                    );
                    y += bounds.size.height + px(gap);
                }
            }
        }
        places
    }
}

fn of_list(candidate: &str, prefix: &str) -> bool {
    candidate == prefix
        || candidate
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with('/'))
}

fn shared(list: &str, key: &str) -> String {
    format!("{list}\0{key}")
}

fn own(list: &str, part: &str, key: &str) -> String {
    format!("{list}\0{part}\0{key}")
}

fn stepped(
    order: &[String],
    dragged: &str,
    middle: f32,
    middles: &HashMap<String, f32>,
) -> Option<Vec<String>> {
    let at = order.iter().position(|key| key == dragged)?;
    let swap = if at > 0
        && middles
            .get(&order[at - 1])
            .is_some_and(|above| middle < *above)
    {
        Some(at - 1)
    } else if at + 1 < order.len()
        && middles
            .get(&order[at + 1])
            .is_some_and(|below| middle > *below)
    {
        Some(at + 1)
    } else {
        None
    }?;
    let mut next = order.to_vec();
    next.swap(at, swap);
    Some(next)
}

#[cfg(test)]
mod tests {
    use super::{Flow, Reorder, of_list, stepped};
    use gpui_kit::{Bounds, point, px, size};
    use std::collections::HashMap;
    use std::time::Instant;

    #[test]
    fn list_prefix_matches_exact_or_slash_descendant() {
        assert!(of_list("lanes", "lanes"));
        assert!(of_list("lanes/cpu", "lanes"));
        assert!(!of_list("lanes2", "lanes"));
    }

    #[test]
    fn stepped_swaps_with_passed_neighbour() {
        let order = vec!["a".to_owned(), "b".to_owned(), "c".to_owned()];
        let middles = HashMap::from([("b".to_owned(), 50.0), ("c".to_owned(), 90.0)]);
        assert_eq!(stepped(&order, "a", 40.0, &middles), None);
        assert_eq!(
            stepped(&order, "a", 60.0, &middles),
            Some(vec!["b".to_owned(), "a".to_owned(), "c".to_owned()])
        );
    }

    #[test]
    fn stack_drag_swaps_and_glides_on_release() {
        let now = Instant::now();
        let reorder = Reorder::default();
        reorder.note(
            "lanes",
            "",
            "",
            Bounds {
                origin: point(px(0.), px(0.)),
                size: size(px(200.), px(120.)),
            },
        );
        for (idx, key) in ["a", "b", "c"].into_iter().enumerate() {
            reorder.note(
                "lanes",
                "",
                key,
                Bounds {
                    origin: point(px(0.), px(idx as f32 * 40.)),
                    size: size(px(200.), px(30.)),
                },
            );
        }
        reorder.press(point(px(10.), px(10.)));
        let order = vec!["a".to_owned(), "b".to_owned(), "c".to_owned()];
        assert!(reorder.take(
            "lanes",
            "",
            "a",
            Flow::Stack { gap: 10. },
            order,
            point(px(10.), px(15.))
        ));
        assert!(reorder.lifted("lanes").is_some() && reorder.lifted("other").is_none());
        assert!(reorder.follow(point(px(10.), px(60.)), true, now));
        assert_eq!(
            reorder.lifted("lanes").unwrap().order,
            vec!["b".to_owned(), "a".to_owned(), "c".to_owned()]
        );
        let lift = reorder.release(true, now).unwrap();
        assert_eq!(
            lift.moved(),
            Some(["b".to_owned(), "a".to_owned(), "c".to_owned()].as_slice())
        );
        assert!(!reorder.dragging() && reorder.moving(now));
    }
}
