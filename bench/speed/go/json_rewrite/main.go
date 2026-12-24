package main

import (
	"encoding/json"
	"fmt"
	"log"
	"os"
)

// Go writes the keys of a map in alphabetical order. A type with all fields keeps their order, and is what one writes in Go anyway.
type user struct {
	ID      int      `json:"id"`
	Name    string   `json:"name"`
	Email   string   `json:"email"`
	Active  bool     `json:"active"`
	Score   int      `json:"score"`
	Balance float64  `json:"balance"`
	Tags    []string `json:"tags"`
	Address struct {
		Street  string `json:"street"`
		City    string `json:"city"`
		Country string `json:"country"`
	} `json:"address"`
	Note    *string `json:"note"`
	Checked bool    `json:"checked"`
}

func main() {
	text, err := os.ReadFile("users.json")
	if err != nil {
		log.Fatal(err)
	}
	var users []user
	if err := json.Unmarshal(text, &users); err != nil {
		log.Fatal(err)
	}
	for i := range users {
		if users[i].Score < 10 {
			users[i].Active = false
		}
		users[i].Checked = true
	}
	out, err := json.Marshal(users)
	if err != nil {
		log.Fatal(err)
	}
	if err := os.WriteFile("out.json", out, 0o644); err != nil {
		log.Fatal(err)
	}
	fmt.Println(len(users))
}
