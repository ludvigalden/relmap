module "services_auth" {
  source      = "../modules/worker"
  name        = "services-auth"
  script_name = "${var.prefix}-services-auth"
  bindings = {
    DB     = { type = "d1", ref = "auth" }
    MAILER = { type = "service", ref = "services-mailer" }
    CODES  = { type = "queue", ref = "auth-codes", job = "auth-code.v1" }
    OTP    = { type = "secret", ref = "otp-key" }
    LIMIT  = { type = "rate_limit", ref = "1001", limit = 5, period = 60 }
  }
  consumes = ["auth-codes"]
}

module "d1_auth" {
  source        = "../modules/d1"
  database_name = "${var.prefix}-auth"
}
