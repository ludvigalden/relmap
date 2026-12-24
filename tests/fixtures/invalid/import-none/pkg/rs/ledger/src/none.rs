// Only the first segment of a path names a crate, `use<…>` lists what a
// return type captures, and `r#use` is a name.
use crate::{round::{self, half_even}, tern_report::Never};
use {crate::{total, tern_report}, self::tern_report};

fn f<T>(r#use: T) -> impl Sized + use<T> {
    r#use
}

fn page() -> Markup {
    html! { <use tern_report="x"/> }
}
