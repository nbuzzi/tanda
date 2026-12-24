import java.util.HashMap;
import java.util.Map;

class MapKeys {
    public static void main(String[] args) {
        Map<String, Integer> map = new HashMap<>();
        for (int i = 0; i < 1_000_000; i++) map.put("key" + i, i);
        long total = 0;
        for (int i = 0; i < 1_000_000; i++) total += map.get("key" + i);
        System.out.println(map.size() + " " + total);
    }
}
