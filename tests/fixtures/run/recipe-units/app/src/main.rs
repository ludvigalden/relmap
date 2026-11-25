const BANNER: &str = include_str!("../../assets/banner.txt");

fn main() {
    print!("{BANNER}");
    println!("{}", lib::MARKER);
}
