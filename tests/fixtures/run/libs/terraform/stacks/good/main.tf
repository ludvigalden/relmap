terraform {
  required_version = ">= 1.6"
  required_providers {
    null = {
      source  = "hashicorp/null"
      version = "3.2.4"
    }
  }
}

variable "v" {
  type        = string
  description = "A trigger"
}

resource "null_resource" "a" {
  triggers = {
    v = var.v
  }
}
