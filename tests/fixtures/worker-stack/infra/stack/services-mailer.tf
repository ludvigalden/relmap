module "services_mailer" {
  source      = "../modules/worker"
  name        = "services-mailer"
  script_name = "${var.prefix}-services-mailer"
  bindings = {
    CACHE = { type = "kv", ref = "mailer-cache" }
  }
}
