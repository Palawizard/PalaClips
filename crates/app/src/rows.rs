use std::rc::Rc;

use slint::{Model, ModelRc, VecModel};

pub struct Rows<T>(Rc<VecModel<T>>);

impl<T> Default for Rows<T> {
    fn default() -> Self {
        Self(Rc::new(VecModel::default()))
    }
}

impl<T: Clone + 'static> Rows<T> {
    pub fn model(&self) -> ModelRc<T> {
        self.0.clone().into()
    }

    pub fn len(&self) -> usize {
        self.0.row_count()
    }

    // A row left alone is not drawn again and keeps its focus and its animations.
    pub fn update<K: PartialEq>(
        &self,
        wanted: Vec<T>,
        key: impl Fn(&T) -> K,
        same: impl Fn(&T, &T) -> bool,
    ) {
        let rows = &self.0;
        let count = wanted.len();
        for (index, row) in wanted.into_iter().enumerate() {
            let place = (index..rows.row_count()).find(|place| {
                rows.row_data(*place)
                    .is_some_and(|shown| key(&shown) == key(&row))
            });
            match place {
                None => rows.insert(index, row),
                Some(place) => {
                    for _ in index..place {
                        rows.remove(index);
                    }
                    if rows
                        .row_data(index)
                        .is_some_and(|shown| !same(&shown, &row))
                    {
                        rows.set_row_data(index, row);
                    }
                }
            }
        }
        while rows.row_count() > count {
            rows.remove(count);
        }
    }

    pub fn replace(&self, wanted: Vec<T>)
    where
        T: PartialEq,
    {
        self.update(wanted, |_| (), T::eq);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::pin::Pin;

    use slint::private_unstable_api::re_exports::{
        ModelChangeListener, ModelChangeListenerContainer,
    };

    use super::*;

    type Row = (&'static str, i32);

    fn shown(rows: &Rows<Row>) -> Vec<Row> {
        rows.0.iter().collect()
    }

    fn update(rows: &Rows<Row>, wanted: &[Row]) -> Vec<Row> {
        rows.update(wanted.to_vec(), |row| row.0, Row::eq);
        shown(rows)
    }

    #[test]
    fn the_rows_become_the_wanted_ones_whatever_moved() {
        let rows = Rows::default();
        for wanted in [
            &[("a", 1), ("b", 1), ("c", 1)][..],
            &[("new", 1), ("a", 1), ("b", 2), ("c", 1)],
            &[("c", 1), ("new", 1)],
            &[("b", 1), ("c", 3), ("a", 1)],
            &[],
        ] {
            assert_eq!(update(&rows, wanted), wanted);
        }
    }

    #[derive(Default)]
    struct Changes(RefCell<Vec<(&'static str, usize)>>);

    impl ModelChangeListener for Changes {
        fn row_changed(self: Pin<&Self>, row: usize) {
            self.0.borrow_mut().push(("changed", row));
        }

        fn row_added(self: Pin<&Self>, row: usize, _: usize) {
            self.0.borrow_mut().push(("added", row));
        }

        fn row_removed(self: Pin<&Self>, row: usize, _: usize) {
            self.0.borrow_mut().push(("removed", row));
        }

        fn reset(self: Pin<&Self>) {
            self.0.borrow_mut().push(("reset", 0));
        }
    }

    #[test]
    fn unchanged_rows_are_left_alone() {
        let rows = Rows::default();
        update(&rows, &[("a", 1), ("b", 1), ("c", 1)]);
        let changes = Box::pin(ModelChangeListenerContainer::<Changes>::default());
        rows.0
            .model_tracker()
            .attach_peer(changes.as_ref().model_peer());
        let seen = || std::mem::take(&mut *changes.0.borrow_mut());
        update(&rows, &[("a", 1), ("b", 1), ("c", 1)]);
        assert_eq!(seen(), []);
        update(&rows, &[("a", 1), ("b", 2), ("c", 1)]);
        assert_eq!(seen(), [("changed", 1)]);
        update(&rows, &[("new", 1), ("a", 1), ("c", 1)]);
        assert_eq!(seen(), [("added", 0), ("removed", 2)]);
    }

    #[test]
    fn rows_without_a_key_are_changed_in_place() {
        let rows = Rows::default();
        rows.replace(vec![1, 2, 3]);
        rows.replace(vec![4, 2]);
        assert_eq!(rows.0.iter().collect::<Vec<_>>(), [4, 2]);
    }
}
