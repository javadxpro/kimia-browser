import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

/// KIMIA Flutter UI (embedded add-to-app module).
///
/// Communication with the Kotlin host goes through the `kimia/host`
/// MethodChannel (see KimiaFlutterBridge.kt):
///  - `getHomeData()` -> { bookmarks:int, history:int, downloads:int,
///                         accent:int (ARGB), themeMode:String }
///  - `openUrl({url})` -> Kotlin opens the URL in the browser and closes
///                        this Flutter activity.
///  - `openDest({dest})` -> Kotlin navigates the Compose UI to a
///                        destination (BOOKMARKS, HISTORY, DOWNLOADS,
///                        SETTINGS, TABS) and closes this activity.
const MethodChannel _channel = MethodChannel('kimia/host');

// KIMIA calm palette anchors (mirrors ui/theme/Theme.kt).
const Color _turquoise = Color(0xFF1FA8A0);
const Color _deepNavy = Color(0xFF152A42);
const Color _navyCanvas = Color(0xFF0A1424);
const Color _lavender = Color(0xFF8F8AD4);

void main() {
  runApp(const KimiaFlutterApp());
}

class KimiaFlutterApp extends StatefulWidget {
  const KimiaFlutterApp({super.key});

  @override
  State<KimiaFlutterApp> createState() => _KimiaFlutterAppState();
}

class _KimiaFlutterAppState extends State<KimiaFlutterApp> {
  Map<dynamic, dynamic>? _data;
  bool _loading = true;
  String? _error;

  @override
  void initState() {
    super.initState();
    _fetch();
  }

  Future<void> _fetch() async {
    setState(() {
      _loading = true;
      _error = null;
    });
    try {
      final result =
          await _channel.invokeMapMethod<dynamic, dynamic>('getHomeData');
      if (!mounted) return;
      setState(() {
        _data = result;
        _loading = false;
      });
    } on PlatformException catch (e) {
      if (!mounted) return;
      setState(() {
        _error = e.message ?? e.code;
        _loading = false;
      });
    } catch (e) {
      if (!mounted) return;
      setState(() {
        _error = e.toString();
        _loading = false;
      });
    }
  }

  ThemeMode get _themeMode {
    final mode = (_data?['themeMode'] as String?) ?? 'SYSTEM';
    switch (mode) {
      case 'DARK':
        return ThemeMode.dark;
      case 'LIGHT':
        return ThemeMode.light;
      default:
        return ThemeMode.system;
    }
  }

  Color get _seed {
    final accent = _data?['accent'];
    if (accent is int) return Color(accent & 0xFFFFFFFF);
    return _turquoise;
  }

  int _count(String key) {
    final v = _data?[key];
    return v is int ? v : 0;
  }

  Future<void> _openUrl(String raw) async {
    var url = raw.trim();
    if (url.isEmpty()) return;
    if (!url.contains('://')) url = 'https://$url';
    await _channel.invokeMethod<void>('openUrl', {'url': url});
  }

  Future<void> _openDest(String dest) async {
    await _channel.invokeMethod<void>('openDest', {'dest': dest});
  }

  @override
  Widget build(BuildContext context) {
    final seed = _seed;
    return MaterialApp(
      title: 'KIMIA',
      debugShowCheckedModeBanner: false,
      themeMode: _themeMode,
      theme: ThemeData(
        useMaterial3: true,
        colorScheme:
            ColorScheme.fromSeed(seedColor: seed, brightness: Brightness.light),
        scaffoldBackgroundColor: const Color(0xFFEDF2F5),
      ),
      darkTheme: ThemeData(
        useMaterial3: true,
        colorScheme:
            ColorScheme.fromSeed(seedColor: seed, brightness: Brightness.dark),
        scaffoldBackgroundColor: _navyCanvas,
      ),
      home: _HomePage(
        loading: _loading,
        error: _error,
        seed: seed,
        bookmarks: _count('bookmarks'),
        history: _count('history'),
        downloads: _count('downloads'),
        onRetry: _fetch,
        onOpenUrl: _openUrl,
        onOpenDest: _openDest,
      ),
    );
  }
}

class _HomePage extends StatefulWidget {
  const _HomePage({
    required this.loading,
    required this.error,
    required this.seed,
    required this.bookmarks,
    required this.history,
    required this.downloads,
    required this.onRetry,
    required this.onOpenUrl,
    required this.onOpenDest,
  });

  final bool loading;
  final String? error;
  final Color seed;
  final int bookmarks;
  final int history;
  final int downloads;
  final VoidCallback onRetry;
  final void Function(String url) onOpenUrl;
  final void Function(String dest) onOpenDest;

  @override
  State<_HomePage> createState() => _HomePageState();
}

class _HomePageState extends State<_HomePage> {
  final TextEditingController _urlController = TextEditingController();

  @override
  void dispose() {
    _urlController.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    return Scaffold(
      body: SingleChildScrollView(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            _header(context),
            Padding(
              padding: const EdgeInsets.fromLTRB(16, 20, 16, 24),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  _bridgeStatus(scheme),
                  const SizedBox(height: 16),
                  if (widget.loading)
                    const Padding(
                      padding: EdgeInsets.symmetric(vertical: 40),
                      child: Center(child: CircularProgressIndicator()),
                    )
                  else if (widget.error != null)
                    _errorCard(scheme)
                  else ...[
                    _statsRow(scheme),
                    const SizedBox(height: 20),
                    _urlCard(scheme),
                    const SizedBox(height: 20),
                    _destButtons(scheme),
                  ],
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }

  Widget _header(BuildContext context) {
    final start = Color.lerp(widget.seed, _deepNavy, 0.45) ?? _deepNavy;
    return Container(
      padding: const EdgeInsets.fromLTRB(20, 44, 20, 28),
      decoration: BoxDecoration(
        gradient: LinearGradient(
          begin: Alignment.topLeft,
          end: Alignment.bottomRight,
          colors: [start, widget.seed, _lavender],
        ),
        borderRadius: const BorderRadius.vertical(bottom: Radius.circular(28)),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          const Text(
            'KIMIA',
            style: TextStyle(
              fontSize: 34,
              fontWeight: FontWeight.w800,
              letterSpacing: 2,
              color: Colors.white,
            ),
          ),
          const SizedBox(height: 6),
          Text(
            'Flutter UI · connected to the Kotlin core',
            style: TextStyle(
              fontSize: 14,
              color: Colors.white.withOpacity(0.85),
            ),
          ),
        ],
      ),
    );
  }

  Widget _bridgeStatus(ColorScheme scheme) {
    final connected = widget.error == null && !widget.loading;
    return Row(
      children: [
        Container(
          width: 10,
          height: 10,
          decoration: BoxDecoration(
            shape: BoxShape.circle,
            color: connected ? const Color(0xFF2E9E77) : scheme.error,
          ),
        ),
        const SizedBox(width: 8),
        Text(
          connected
              ? 'Kotlin bridge connected (MethodChannel kimia/host)'
              : 'Waiting for Kotlin host…',
          style: TextStyle(fontSize: 13, color: scheme.onSurfaceVariant),
        ),
      ],
    );
  }

  Widget _errorCard(ColorScheme scheme) {
    return Card(
      color: scheme.errorContainer,
      child: Padding(
        padding: const EdgeInsets.all(16),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Row(
              children: [
                Icon(Icons.error_outline, color: scheme.onErrorContainer),
                const SizedBox(width: 8),
                Text(
                  'Bridge error',
                  style: TextStyle(
                    fontWeight: FontWeight.w600,
                    color: scheme.onErrorContainer,
                  ),
                ),
              ],
            ),
            const SizedBox(height: 8),
            Text(
              widget.error ?? '',
              style: TextStyle(color: scheme.onErrorContainer),
            ),
            const SizedBox(height: 12),
            FilledButton.icon(
              onPressed: widget.onRetry,
              icon: const Icon(Icons.refresh),
              label: const Text('Retry'),
            ),
          ],
        ),
      ),
    );
  }

  Widget _statsRow(ColorScheme scheme) {
    return Row(
      children: [
        Expanded(
          child: _statCard(
            scheme,
            Icons.bookmark,
            widget.bookmarks,
            'Bookmarks',
          ),
        ),
        const SizedBox(width: 12),
        Expanded(
          child: _statCard(scheme, Icons.history, widget.history, 'History'),
        ),
        const SizedBox(width: 12),
        Expanded(
          child: _statCard(
            scheme,
            Icons.download,
            widget.downloads,
            'Downloads',
          ),
        ),
      ],
    );
  }

  Widget _statCard(ColorScheme scheme, IconData icon, int value, String label) {
    return Card(
      elevation: 0,
      color: scheme.surfaceContainerHighest,
      shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(20)),
      child: Padding(
        padding: const EdgeInsets.symmetric(vertical: 16, horizontal: 8),
        child: Column(
          children: [
            Icon(icon, color: scheme.primary),
            const SizedBox(height: 6),
            Text(
              '$value',
              style: const TextStyle(fontSize: 20, fontWeight: FontWeight.w700),
            ),
            Text(
              label,
              style: TextStyle(fontSize: 12, color: scheme.onSurfaceVariant),
            ),
          ],
        ),
      ),
    );
  }

  Widget _urlCard(ColorScheme scheme) {
    return Card(
      elevation: 0,
      color: scheme.surfaceContainerHighest,
      shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(24)),
      child: Padding(
        padding: const EdgeInsets.all(16),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Text(
              'Open a page in KIMIA Browser',
              style: TextStyle(
                fontWeight: FontWeight.w600,
                color: scheme.onSurface,
              ),
            ),
            const SizedBox(height: 12),
            TextField(
              controller: _urlController,
              keyboardType: TextInputType.url,
              decoration: InputDecoration(
                hintText: 'example.com or https://…',
                prefixIcon: const Icon(Icons.open_in_browser),
                filled: true,
                fillColor: scheme.surface,
                border: OutlineInputBorder(
                  borderRadius: BorderRadius.circular(28),
                  borderSide: BorderSide.none,
                ),
              ),
              onSubmitted: (v) => widget.onOpenUrl(v),
            ),
            const SizedBox(height: 12),
            FilledButton.icon(
              onPressed: () => widget.onOpenUrl(_urlController.text),
              icon: const Icon(Icons.arrow_forward),
              label: const Text('Open in KIMIA'),
            ),
          ],
        ),
      ),
    );
  }

  Widget _destButtons(ColorScheme scheme) {
    Widget button(IconData icon, String label, String dest) {
      return ActionChip(
        avatar: Icon(icon, size: 18, color: scheme.primary),
        label: Text(label),
        onPressed: () => widget.onOpenDest(dest),
      );
    }

    return Wrap(
      spacing: 10,
      runSpacing: 10,
      children: [
        button(Icons.bookmark, 'Bookmarks', 'BOOKMARKS'),
        button(Icons.history, 'History', 'HISTORY'),
        button(Icons.download, 'Downloads', 'DOWNLOADS'),
        button(Icons.settings, 'Settings', 'SETTINGS'),
        button(Icons.layers, 'Tabs', 'TABS'),
      ],
    );
  }
}
