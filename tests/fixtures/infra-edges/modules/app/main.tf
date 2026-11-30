variable "name" {
  type = string
}

module "net" {
  source = "../net"
}

output "name" {
  value = var.name
}
