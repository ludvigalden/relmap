-- name: GetAuthor :one
SELECT * FROM authors WHERE id = ? LIMIT 1;

-- name: DeleteAuthors :exec
DELETE FROM authors;
