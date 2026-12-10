;; Never returns: a fuel or time limit is what ends it.
(module
  (memory (export "memory") 1)
  (func $start (export "_start")
    (loop $again (br $again))))
