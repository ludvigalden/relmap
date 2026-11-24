# The mailer calls back into auth, which already binds the mailer: a
# cycle of service bindings.
module "services_mailer" {
  source      = "../modules/worker"
  name        = "services-mailer"
  script_name = "${var.prefix}-services-mailer"
  bindings = {
    CACHE = { type = "kv", ref = "mailer-cache" }
    AUTH  = { type = "service", ref = "services-auth" }
  }
}
