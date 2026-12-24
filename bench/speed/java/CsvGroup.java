import com.fasterxml.jackson.databind.DeserializationFeature;
import com.fasterxml.jackson.databind.MappingIterator;
import com.fasterxml.jackson.dataformat.csv.CsvMapper;
import com.fasterxml.jackson.dataformat.csv.CsvSchema;
import java.io.File;
import java.io.IOException;
import java.util.Comparator;
import java.util.HashMap;
import java.util.Locale;
import java.util.Map;

// Java has no CSV reader of its own. This is the one of Jackson, which also reads the JSON of the other programs.
class CsvGroup {
    record Sale(String region, long units, double price) {}

    static class Group {
        long count, units;
        double revenue;
    }

    public static void main(String[] args) throws IOException {
        Map<String, Group> groups = new HashMap<>();
        var reader = new CsvMapper().readerFor(Sale.class).with(CsvSchema.emptySchema().withHeader())
            .without(DeserializationFeature.FAIL_ON_UNKNOWN_PROPERTIES);
        try (MappingIterator<Sale> sales = reader.readValues(new File("sales.csv"))) {
            while (sales.hasNext()) {
                Sale sale = sales.next();
                Group group = groups.computeIfAbsent(sale.region(), region -> new Group());
                group.count++;
                group.units += sale.units();
                group.revenue += sale.units() * sale.price();
            }
        }
        groups.entrySet().stream()
            .sorted(Comparator.comparingDouble(entry -> -entry.getValue().revenue))
            .forEach(entry -> {
                Group g = entry.getValue();
                System.out.println(String.format(Locale.ROOT, "%s %d %d %.2f", entry.getKey(), g.count, g.units, g.revenue));
            });
    }
}
