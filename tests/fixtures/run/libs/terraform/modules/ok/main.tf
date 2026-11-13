terraform {
  required_version = ">= 1.6"
}

variable "name" {
  type        = string
  description = "The name"
}

output "name" {
  value       = var.name
  description = "The name"
}
