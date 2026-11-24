pub fn a() {}

#[cfg(test)]
mod tests {
    #[tokio::test(flavor = "current_thread")]
    async fn polls() {}
}
