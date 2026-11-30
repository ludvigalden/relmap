# A call commented out makes no edge:
# module "old" {
#   source = "../../modules/old"
# }

module "app" {
  source = "../../modules/app"
  name   = "prod"
}

/* A registry module and a remote one are no paths of the repository. */
module "consul" {
  source  = "hashicorp/consul/aws"
  version = "0.12.0"
}

module "vpc" {
  source = "git::https://example.com/vpc.git?ref=v1.2.0"
}
/*
module "older" {
  source = "../../modules/older"
}
*/
