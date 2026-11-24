# The provider's own resource: the worker named by script_name, and a
# list of bindings, a service binding naming its worker in service.
resource "cloudflare_workers_script" "workers_sync" {
  account_id  = var.account_id
  script_name = "workers-sync"
  bindings = [
    {
      type    = "service"
      name    = "AUTH"
      service = "services-auth"
    },
    { type = "d1", name = "DB", id = cloudflare_d1_database.sync.id },
  ]
}
