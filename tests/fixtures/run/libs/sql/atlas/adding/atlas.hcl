env "local" {
  dev = "sqlite://dev?mode=memory"
  migration {
    dir = "file://migrations"
  }
}
