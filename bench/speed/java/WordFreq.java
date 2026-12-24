import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Comparator;
import java.util.HashMap;
import java.util.Locale;
import java.util.Map;

class WordFreq {
    public static void main(String[] args) throws IOException {
        Map<String, Integer> count = new HashMap<>();
        for (String word : Files.readString(Path.of("book.txt")).toLowerCase(Locale.ROOT).strip().split("\\s+")) {
            count.merge(word, 1, Integer::sum);
        }
        count.entrySet().stream()
            .sorted(Map.Entry.<String, Integer>comparingByValue(Comparator.reverseOrder()).thenComparing(Map.Entry.comparingByKey()))
            .limit(20)
            .forEach(entry -> System.out.println(entry.getKey() + " " + entry.getValue()));
    }
}
