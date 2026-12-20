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

    // Rows that did not change are left alone: the interface only redraws the others and keeps
    // the focus and the animations of the elements already shown.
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

    #[test]
    fn rows_without_a_key_are_changed_in_place() {
        let rows = Rows::default();
        rows.replace(vec![1, 2, 3]);
        rows.replace(vec![4, 2]);
        assert_eq!(rows.0.iter().collect::<Vec<_>>(), [4, 2]);
    }
}
