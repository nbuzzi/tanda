package main

import (
	"encoding/csv"
	"encoding/json"
	"fmt"
	"io"
	"log"
	"os"
	"slices"
	"strconv"
)

type customer struct {
	ID      int    `json:"id"`
	Country string `json:"country"`
}

func main() {
	text, err := os.ReadFile("customers.json")
	if err != nil {
		log.Fatal(err)
	}
	var customers []customer
	if err := json.Unmarshal(text, &customers); err != nil {
		log.Fatal(err)
	}
	country := make(map[int]string, len(customers))
	for _, c := range customers {
		country[c.ID] = c.Country
	}

	file, err := os.Open("orders.csv")
	if err != nil {
		log.Fatal(err)
	}
	defer file.Close()
	rows := csv.NewReader(file)
	if _, err := rows.Read(); err != nil { // the names of the columns
		log.Fatal(err)
	}
	totals := map[string]int{}
	unknown := 0
	for {
		row, err := rows.Read()
		if err == io.EOF {
			break
		}
		if err != nil {
			log.Fatal(err)
		}
		id, err := strconv.Atoi(row[1])
		if err != nil {
			log.Fatal(err)
		}
		cents, err := strconv.Atoi(row[2])
		if err != nil {
			log.Fatal(err)
		}
		if name, ok := country[id]; ok {
			totals[name] += cents
		} else {
			unknown++
		}
	}
	names := make([]string, 0, len(totals))
	for name := range totals {
		names = append(names, name)
	}
	slices.Sort(names)
	for _, name := range names {
		fmt.Println(name, totals[name])
	}
	fmt.Println("unknown", unknown)
}
