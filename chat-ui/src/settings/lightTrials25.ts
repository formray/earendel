// Same-precision, text-only comparison. Keep these records separate from download offers.
export interface LightTrial25 {
  quant?: 'Q4_K_M' | 'Q8_0';
  name: string;
  size: string;
  paramsB: number;
  bitsPerWeight: number;
  sha256: string;
  matches: number;
  total: number;
  medianMs: number;
  rssGB: number;
  avoidedTool?: boolean;
  promptTokens?: number;
  reasoningCount?: number;
  truncated: number;
  tools: number;
  strict: number;
}

export const lightTrials25: LightTrial25[] = [
  {"quant": "Q4_K_M", "name": "Nemotron 3 Nano 4B", "size": "4B", "sha256": "be5d9a656a51922f24f1f09a759cebb694e1f5d9728bf0ef9f8c972c5a0b5ef2", "paramsB": 3.974, "bitsPerWeight": 5.7, "matches": 13, "total": 20, "strict": 8, "tools": 2, "promptTokens": 3558, "avoidedTool": true, "reasoningCount": 0, "truncated": 0, "medianMs": 260.93, "rssGB": 7.909},
  {"quant": "Q4_K_M", "name": "Ministral 3 8B", "size": "8B", "sha256": "33e7a72cf5e6e2cfc2f2847075acc013d68bba023e35310cef86b5cf8fdca761", "paramsB": 8.49, "bitsPerWeight": 4.89, "matches": 6, "total": 20, "strict": 5, "tools": 2, "promptTokens": 23132, "avoidedTool": true, "reasoningCount": 0, "truncated": 0, "medianMs": 418.13, "rssGB": 7.817},
  {"quant": "Q4_K_M", "name": "Granite 4.2 8B", "size": "8B", "sha256": "16a9369d0805f80b7377d25d87f937a90c05dc04ad79173a52001e42c9aab311", "paramsB": 8.792, "bitsPerWeight": 4.86, "matches": 10, "total": 20, "strict": 8, "tools": 2, "promptTokens": 3522, "avoidedTool": true, "reasoningCount": 0, "truncated": 2, "medianMs": 544.35, "rssGB": 8.549},
  {"quant": "Q4_K_M", "name": "Granite 4.2 3B", "size": "3B", "sha256": "e0406663965846ae22a403456eb826ccce5f450840491f71952f18a7cb78e7d5", "paramsB": 3.66, "bitsPerWeight": 4.9, "matches": 8, "total": 20, "strict": 6, "tools": 2, "promptTokens": 3522, "avoidedTool": true, "reasoningCount": 0, "truncated": 4, "medianMs": 318.33, "rssGB": 3.93},
  {"quant": "Q4_K_M", "name": "LFM3 1.7B", "size": "1.7B", "sha256": "3793e1e6e2266919d6e015287221b41100175a98eddaba92e111aed3b05c93c4", "paramsB": 1.729, "bitsPerWeight": 5.05, "matches": 6, "total": 20, "strict": 5, "tools": 2, "promptTokens": 2122, "avoidedTool": true, "reasoningCount": 0, "truncated": 4, "medianMs": 295.89, "rssGB": 1.555},
  {"quant": "Q4_K_M", "name": "Ministral 3 3B", "size": "3B", "sha256": "9ed150d4367e68df0ac8e1540f6ddc65b42d0ee26378329d1ecbca60f93fc5f8", "paramsB": 3.429, "bitsPerWeight": 4.99, "matches": 5, "total": 20, "strict": 4, "tools": 2, "promptTokens": 23132, "avoidedTool": true, "reasoningCount": 0, "truncated": 0, "medianMs": 157.01, "rssGB": 4.194},
  {"quant": "Q4_K_M", "name": "Nanbeige 4.3 3B", "size": "3B", "sha256": "13e6af49c47760a4f05cb438ca6d0828ff351f937e9f3fd78ae87a54b23c67d8", "paramsB": 4.17, "bitsPerWeight": 5.35, "matches": 4, "total": 20, "strict": 3, "tools": 2, "promptTokens": 4388, "avoidedTool": true, "reasoningCount": 0, "truncated": 2, "medianMs": 1997.76, "rssGB": 6.427},
  {"quant": "Q4_K_M", "name": "K2 Horizon 3.7B", "size": "3.7B", "sha256": "07773aed93890d4f5d08b421430000d5c8d73cefc74fbdc32e67d820f23207b2", "paramsB": 5.058, "bitsPerWeight": 4.97, "matches": 3, "total": 20, "strict": 2, "tools": 2, "promptTokens": 2650, "avoidedTool": false, "reasoningCount": 0, "truncated": 0, "medianMs": 326.74, "rssGB": 6.033},
  {"quant": "Q4_K_M", "name": "Gemma 4 E4B", "size": "E4B", "sha256": "85a896a047553e842f25297ee5b031d64ff30147d9c4af17b1e4b394cd1fab87", "paramsB": 7.518, "bitsPerWeight": 5.28, "matches": 11, "total": 20, "strict": 7, "tools": 2, "promptTokens": 1954, "avoidedTool": true, "reasoningCount": 0, "truncated": 0, "medianMs": 150.12, "rssGB": 5.58},
  {"quant": "Q4_K_M", "name": "Nemotron 3.5 Bolt E4B", "size": "E4B", "sha256": "813360d24b7a366bd376f6ad479d4064d33c00568a9ca69eee514832f31f6514", "paramsB": 7.518, "bitsPerWeight": 6.56, "matches": 14, "total": 20, "strict": 7, "tools": 2, "promptTokens": 1954, "avoidedTool": true, "reasoningCount": 0, "truncated": 0, "medianMs": 144.75, "rssGB": 6.786},
  {"quant": "Q4_K_M", "name": "Qwen3 8B", "size": "8B", "sha256": "d98cdcbd03e17ce47681435b5150e34c1417f50b5c0019dd560e4882c5745785", "paramsB": 8.191, "bitsPerWeight": 4.9, "matches": 7, "total": 20, "strict": 4, "tools": 2, "promptTokens": 2768, "avoidedTool": true, "reasoningCount": 0, "truncated": 0, "medianMs": 360.85, "rssGB": 7.902},
  {"quant": "Q4_K_M", "name": "LFM2.5 2.6B", "size": "2.6B", "sha256": "02a8b7e17487d326e46d68ce0ba24211e1b80a14c4cd0597fa73c1cd697f52ed", "paramsB": 2.697, "bitsPerWeight": 4.94, "matches": 15, "total": 20, "strict": 11, "tools": 2, "promptTokens": 2142, "avoidedTool": true, "reasoningCount": 40, "truncated": 10, "medianMs": 3204.53, "rssGB": 2.209},
  {"quant": "Q4_K_M", "name": "LFM3 VL 2B", "size": "2B", "sha256": "56dac2e192ff0d9ab8507f4f1aeb4aed0463449bbbefaac79497f041c95f21eb", "paramsB": 1.729, "bitsPerWeight": 5.05, "matches": 5, "total": 20, "strict": 4, "tools": 1, "promptTokens": 2122, "avoidedTool": true, "reasoningCount": 0, "truncated": 0, "medianMs": 102.91, "rssGB": 1.557},
  {"quant": "Q8_0", "name": "LFM3 1.7B", "size": "1.7B", "sha256": "8f6b24182258205e9e01e21f1f24a1f208c1e8115578825d202ce39976af20b6", "paramsB": 1.729, "bitsPerWeight": 8.51, "matches": 4, "total": 20, "strict": 2, "tools": 2, "promptTokens": 2122, "avoidedTool": true, "reasoningCount": 0, "truncated": 4, "medianMs": 202.56, "rssGB": 2.301},
  {"quant": "Q8_0", "name": "LFM3 VL 2B", "size": "2B", "sha256": "e138e54189a751d90ea8c0b236360490613ecd465d28d68fa6094d3db7fa6727", "paramsB": 1.729, "bitsPerWeight": 8.51, "matches": 7, "total": 20, "strict": 5, "tools": 2, "promptTokens": 2122, "avoidedTool": true, "reasoningCount": 0, "truncated": 0, "medianMs": 83.94, "rssGB": 2.293},
  {"quant": "Q8_0", "name": "Ministral 3 3B", "size": "3B", "sha256": "70c6e5b77435062a46bfa3f0b9fa21744a10161ed23eabe9fdc47b3fb6711ad3", "paramsB": 3.429, "bitsPerWeight": 8.5, "matches": 5, "total": 20, "strict": 4, "tools": 2, "promptTokens": 23132, "avoidedTool": true, "reasoningCount": 0, "truncated": 0, "medianMs": 221.34, "rssGB": 5.693},
  {"quant": "Q8_0", "name": "Granite 4.2 3B", "size": "3B", "sha256": "fbe986738041418e26de9e123ba740cb654931f85bf572a71bd01f9e6b85e53d", "paramsB": 3.66, "bitsPerWeight": 8.5, "matches": 9, "total": 20, "strict": 7, "tools": 2, "promptTokens": 3522, "avoidedTool": true, "reasoningCount": 0, "truncated": 0, "medianMs": 159.12, "rssGB": 5.543},
  {"quant": "Q8_0", "name": "Nanbeige 4.3 3B", "size": "3B", "sha256": "ce7e36fe9782fbe45d960d3dcca0fce46026b7cffdc7c209ddb8b10b75aad097", "paramsB": 4.17, "bitsPerWeight": 8.5, "matches": 4, "total": 20, "strict": 3, "tools": 2, "promptTokens": 4388, "avoidedTool": true, "reasoningCount": 0, "truncated": 4, "medianMs": 2353.34, "rssGB": 8.082},
  {"quant": "Q8_0", "name": "K2 Horizon 3.7B", "size": "3.7B", "sha256": "8203991019c36dd618145aa76246097252e45283a4f75c0991a0ce902a0ad7d3", "paramsB": 5.058, "bitsPerWeight": 8.5, "matches": 7, "total": 20, "strict": 4, "tools": 2, "promptTokens": 2650, "avoidedTool": true, "reasoningCount": 0, "truncated": 0, "medianMs": 312.47, "rssGB": 8.246},
  {"quant": "Q8_0", "name": "Gemma 4 E4B", "size": "E4B", "sha256": "49008e7cc7edadf154c8748904a89ee86eb6905d220aac568f6b7b92ca6aa0c6", "paramsB": 7.518, "bitsPerWeight": 8.53, "matches": 10, "total": 20, "strict": 6, "tools": 2, "promptTokens": 1954, "avoidedTool": true, "reasoningCount": 0, "truncated": 0, "medianMs": 149.69, "rssGB": 8.637},
  {"quant": "Q8_0", "name": "Nemotron 3.5 Bolt E4B", "size": "E4B", "sha256": "0c0a29a1660ce33bb26e41c7967448682776121c6ab149bfc64398a6cb7a972e", "paramsB": 7.518, "bitsPerWeight": 8.5, "matches": 12, "total": 20, "strict": 7, "tools": 2, "promptTokens": 1954, "avoidedTool": true, "reasoningCount": 0, "truncated": 0, "medianMs": 154.69, "rssGB": 8.605},
];
