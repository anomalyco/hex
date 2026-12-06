package local.hex.bench;

import ly.anoma.hex.typing.*;
import java.io.*;
import java.lang.reflect.*;
import java.util.*;

public final class TraceReplay {
    static String esc(String s) {
        if (s == null) return "null";
        return "\"" + s.replace("\\", "\\\\").replace("\"", "\\\"").replace("\n", "\\n").replace("\t", "\\t") + "\"";
    }
    static String fmt(double d) {
        if (!Double.isFinite(d)) return "null";
        return String.format(Locale.ROOT, "%.4f", d);
    }

    @SuppressWarnings("unchecked")
    public static void main(String[] args) throws Exception {
        String modelPath = args[0];
        String inputPath = args[1];
        String lang = args[2];
        TypingModel model = TypingModel.Companion.file(new File(modelPath), lang);
        KeyGrid grid = Replay.originalGeometry(lang);
        SpatialDecoder decoder = new SpatialDecoder(model);
        TypingWord state = new TypingWord(decoder, true);

        Method searchM = SpatialDecoder.class.getDeclaredMethod(
            "search", List.class, int.class, int.class, int.class, boolean.class, int.class, Lexicon.class
        );
        searchM.setAccessible(true);
        Field foundWordF = Class.forName("ly.anoma.hex.typing.SpatialDecoder$Found").getDeclaredField("word");
        Field foundCostF = Class.forName("ly.anoma.hex.typing.SpatialDecoder$Found").getDeclaredField("cost");
        foundWordF.setAccessible(true);
        foundCostF.setAccessible(true);

        Field tapsF = TypingWord.class.getDeclaredField("taps");
        tapsF.setAccessible(true);
        Field prevF = TypingWord.class.getDeclaredField("previous");
        prevF.setAccessible(true);

        try (BufferedReader reader = new BufferedReader(new FileReader(inputPath))) {
            String line;
            while ((line = reader.readLine()) != null) {
                String[] fields = line.split("\t", -1);
                String typed = fields[0];
                String[] points = fields.length == 2 && !fields[1].isEmpty() ? fields[1].split(" ") : null;
                StringBuilder out = new StringBuilder();
                state.reset("");
                boolean tracked = true;
                List<String> wordJsons = new ArrayList<>();

                for (int i = 0; i < typed.length(); i++) {
                    char key = typed.charAt(i);
                    double x, y;
                    boolean explicit = false;
                    if (points != null) {
                        String[] xy = points[i].split(",");
                        x = Double.parseDouble(xy[0]);
                        y = Double.parseDouble(xy[1]);
                    } else {
                        KeyPoint p = grid.getCentres().get(Character.toLowerCase(key));
                        if (key == ' ') {
                            KeyRect space = grid.getSpace();
                            p = new KeyPoint((space.getLeft() + space.getRight()) / 2, space.getCentreY());
                        }
                        explicit = p == null && Character.isLetter(key);
                        x = p == null ? 0 : p.getX();
                        y = p == null ? 0 : p.getY();
                    }
                    if (!explicit && Character.isLetter(key)) {
                        key = Replay.likelierKey(state, out.toString(), key, x, y, grid);
                    }
                    if (key != ' ' && !Character.isLetter(key)) {
                        out.append(key);
                        state.reset(out.toString());
                        tracked = false;
                    } else if (key == ' ' && !tracked) {
                        out.append(' ');
                        state.reset(out.toString());
                        tracked = true;
                    } else if (key != ' ' && state.getToken().isEmpty() && !Replay.startsWord(state, out.toString()) && !(tracked && out.length() == 0)) {
                        out.append(key);
                        tracked = false;
                    } else if (key == ' ') {
                        String tok = state.getToken();
                        String low = tok.toLowerCase(Locale.ROOT).replace('\u2019', '\'');
                        List<SpatialDecoder.Tap> curTaps = new ArrayList<>((List<SpatialDecoder.Tap>) tapsF.get(state));
                        int prevIdx = prevF.getInt(state);
                        String prevWord = prevIdx >= 0 ? model.text(prevIdx) : null;
                        boolean knownLit = !tok.isEmpty() && state.knows(tok);
                        boolean inMod = model.index(low) >= 0;
                        boolean valLit = model.validLiteral(low);

                        StringBuilder wj = new StringBuilder("{");
                        wj.append("\"typed\":").append(esc(tok));
                        wj.append(",\"prev\":").append(esc(prevWord));
                        wj.append(",\"known\":").append(knownLit);
                        wj.append(",\"inModel\":").append(inMod);
                        wj.append(",\"validLit\":").append(valLit);

                        if (!curTaps.isEmpty() && curTaps.size() == low.length() && low.chars().allMatch(c -> model.code((char) c) != 0 && c != '\'')) {
                            double litSpatial = 0.0;
                            for (int k = 0; k < curTaps.size(); k++) {
                                litSpatial += curTaps.get(k).getCost()[model.code(low.charAt(k))];
                            }
                            int litIdx = model.index(low);
                            Double listedCost = litIdx < 0 ? model.validCost(low) : null;
                            double litLm = litIdx >= 0 ? model.languageCost(prevIdx, litIdx) : (listedCost != null ? listedCost : (knownLit ? 15.0 : 22.0));
                            wj.append(",\"litCost\":").append(fmt(litSpatial + 1.5 * litLm));
                            wj.append(",\"litSp\":").append(fmt(litSpatial));
                            wj.append(",\"litLm\":").append(fmt(litLm));

                            SpatialDecoder.Decision dec = decoder.decide(low, curTaps, prevIdx, false, false, null);
                            wj.append(",\"decReplace\":").append(esc(dec.getReplace()));
                            List<String> rList = new ArrayList<>();
                            for (SpatialDecoder.Reading rd : dec.getReadings()) {
                                rList.add("{\"t\":" + esc(rd.getText()) + ",\"c\":" + fmt(rd.getCost()) + "}");
                            }
                            wj.append(",\"decReadings\":[").append(String.join(",", rList)).append("]");

                            List<Object> found1 = (List<Object>) searchM.invoke(decoder, curTaps, 0, curTaps.size(), 1, false, prevIdx, model);
                            found1.sort(Comparator.comparingDouble((Object o) -> {
                                try { return foundCostF.getDouble(o); } catch (Exception e) { return 999.0; }
                            }));
                            List<String> topSp = new ArrayList<>();
                            List<String> beamW = new ArrayList<>();
                            for (int fIdx = 0; fIdx < found1.size(); fIdx++) {
                                Object fo = found1.get(fIdx);
                                int wId = foundWordF.getInt(fo);
                                String wTxt = model.text(wId);
                                double sp = foundCostF.getDouble(fo);
                                double lm = model.languageCost(prevIdx, wId);
                                beamW.add(esc(wTxt));
                                if (fIdx < 15) {
                                    boolean hp = prevIdx >= 0 && model.pairCost(prevIdx, wId) >= 0;
                                    topSp.add("{\"w\":" + esc(wTxt) + ",\"r\":" + fIdx + ",\"sp\":" + fmt(sp) + ",\"lm\":" + fmt(lm) + ",\"tot\":" + fmt(sp + 1.5 * lm) + ",\"hp\":" + hp + "}");
                                }
                            }
                            wj.append(",\"topSp\":[").append(String.join(",", topSp)).append("]");
                            wj.append(",\"beam1\":[").append(String.join(",", beamW)).append("]");
                        }

                        Correction fix = state.finish(' ', new KeyPoint(x, y), grid, word -> word);
                        if (fix != null) {
                            wj.append(",\"fixOrig\":").append(esc(fix.getOriginal()));
                            wj.append(",\"fixRepl\":").append(esc(fix.getReplacement()));
                            out.replace(out.length() - fix.getOriginal().length(), out.length(), fix.getReplacement());
                        }
                        wj.append("}");
                        wordJsons.add(wj.toString());
                        out.append(' ');
                        state.reset(out.toString());
                    } else {
                        tracked = true;
                        if (explicit) state.explicit(String.valueOf(key));
                        else state.letter(String.valueOf(key), x, y, grid, 0.0);
                        out.append(key);
                    }
                }
                System.out.println("{\"decoded\":" + esc(out.toString().trim()) + ",\"words\":[" + String.join(",", wordJsons) + "]}");
            }
        }
    }
}
