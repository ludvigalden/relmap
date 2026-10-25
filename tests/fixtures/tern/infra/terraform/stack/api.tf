resource "cloudflare_worker" "api" {
  name = "tern-api"
  service_binding {
    name    = "NOTIFY"
    service = "tern-notify"
  }
  d1_database_binding {
    name = "DB"
  }
}
