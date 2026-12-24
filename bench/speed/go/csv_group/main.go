package main

import (
	"cmp"
	"encoding/csv"
	"fmt"
	"io"
	"log"
	"os"
	"slices"
	"strconv"
)

type group struct {
	region       string
	count, units int
	revenue      float64
}

func main() {
	file, err := os.Open("sales.csv")
	if err != nil {
		log.Fatal(err)
	}
	defer file.Close()
	rows := csv.NewReader(file)
	if _, err := rows.Read(); err != nil { // the names of the columns
		log.Fatal(err)
	}
	groups := map[string]*group{}
	for {
		row, err := rows.Read()
		if err == io.EOF {
			break
		}
		if err != nil {
			log.Fatal(err)
		}
		units, err := strconv.Atoi(row[3])
		if err != nil {
			log.Fatal(err)
		}
		price, err := strconv.ParseFloat(row[4], 64)
		if err != nil {
			log.Fatal(err)
		}
		g := groups[row[1]]
		if g == nil {
			g = &group{region: row[1]}
			groups[row[1]] = g
		}
		g.count++
		g.units += units
		g.revenue += float64(units) * price
	}
	sorted := make([]*group, 0, len(groups))
	for _, g := range groups {
		sorted = append(sorted, g)
	}
	slices.SortFunc(sorted, func(a, b *group) int { return cmp.Compare(b.revenue, a.revenue) })
	for _, g := range sorted {
		fmt.Printf("%s %d %d %.2f\n", g.region, g.count, g.units, g.revenue)
	}
}
