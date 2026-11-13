package mocked

// Store keeps values.
type Store interface {
	Get(key string) (string, error)
}
