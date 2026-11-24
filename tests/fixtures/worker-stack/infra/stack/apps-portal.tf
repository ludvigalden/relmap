# Each worker is a module call: its literal name, and a map of bindings
# keyed by the name the code sees, each naming its kind in type and
# what it binds in ref.
module "apps_portal" {
  source      = "../modules/worker"
  name        = "apps-portal"
  script_name = "${var.prefix}-apps-portal"
  bindings = {
    AUTH = { type = "service", ref = "services-auth" }
    # A binding written over several lines reads the same.
    MAILER = {
      type = "service"
      ref  = "services-mailer"
    }
  }
}
