import com.fasterxml.jackson.databind.DeserializationFeature;
import com.fasterxml.jackson.databind.MappingIterator;
import com.fasterxml.jackson.databind.ObjectMapper;
import com.fasterxml.jackson.dataformat.csv.CsvMapper;
import com.fasterxml.jackson.dataformat.csv.CsvSchema;
import java.io.File;
import java.io.IOException;
import java.util.HashMap;
import java.util.Map;
import java.util.TreeMap;

// Java has no JSON and no CSV of its own, so both are read with Jackson.
class JsonCsvJoin {
    record Customer(long id, String country) {}

    record Order(long customer, long cents) {}

    public static void main(String[] args) throws IOException {
        Map<Long, String> country = new HashMap<>();
        var json = new ObjectMapper().readerFor(Customer[].class).without(DeserializationFeature.FAIL_ON_UNKNOWN_PROPERTIES);
        for (Customer c : json.<Customer[]>readValue(new File("customers.json"))) country.put(c.id(), c.country());

        Map<String, Long> totals = new TreeMap<>();
        long unknown = 0;
        var csv = new CsvMapper().readerFor(Order.class).with(CsvSchema.emptySchema().withHeader())
            .without(DeserializationFeature.FAIL_ON_UNKNOWN_PROPERTIES);
        try (MappingIterator<Order> orders = csv.readValues(new File("orders.csv"))) {
            while (orders.hasNext()) {
                Order order = orders.next();
                String name = country.get(order.customer());
                if (name == null) unknown++;
                else totals.merge(name, order.cents(), Long::sum);
            }
        }
        totals.forEach((name, cents) -> System.out.println(name + " " + cents));
        System.out.println("unknown " + unknown);
    }
}
