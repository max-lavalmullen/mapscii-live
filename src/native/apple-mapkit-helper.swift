import Foundation
import MapKit
import CoreLocation

struct PlaceResult: Codable {
  let name: String
  let address: String
  let lat: Double
  let lon: Double
  let category: String
  let rank: Int
}

struct PointCoord: Codable {
  let lat: Double
  let lon: Double
}

struct DirectionsResult: Codable {
  let distanceMeters: Double
  let durationSeconds: Double
  let summary: String
  let geometry: [PointCoord]
}

func emitJSON<T: Encodable>(_ value: T) {
  let encoder = JSONEncoder()
  if let data = try? encoder.encode(value), let str = String(data: data, encoding: .utf8) {
    print(str)
  } else {
    print("[]")
  }
}

func mapCategory(_ poi: MKPointOfInterestCategory?) -> String {
  guard let poi = poi else { return "poi" }
  switch poi {
  case .airport: return "airport"
  case .publicTransport: return "transit"
  case .park, .nationalPark, .beach, .campground: return "park"
  case .museum, .theater, .university, .stadium, .zoo, .aquarium, .amusementPark: return "landmark"
  default: return "poi"
  }
}

func extractCoord(_ item: MKMapItem) -> CLLocationCoordinate2D {
  if #available(macOS 26.0, *) {
    return item.location.coordinate
  } else {
    return item.placemark.coordinate
  }
}

func extractAddress(_ item: MKMapItem) -> String {
  if #available(macOS 26.0, *) {
    if let full = item.address?.fullAddress, !full.isEmpty {
      return full
    }
    if let short = item.address?.shortAddress, !short.isEmpty {
      return short
    }
  }
  let pm = item.placemark
  let parts = [pm.thoroughfare, pm.locality, pm.administrativeArea, pm.country].compactMap { $0 }
  return parts.joined(separator: ", ")
}

func runUntilDone(_ flag: () -> Bool, timeout: TimeInterval = 7.0) {
  let deadline = Date().addingTimeInterval(timeout)
  while !flag() && Date() < deadline {
    RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.05))
  }
}

let args = CommandLine.arguments
if args.count < 2 {
  fputs("Usage: apple-mapkit-helper <search|nearby|reverse|directions> ...\n", stderr)
  exit(1)
}

let command = args[1]

switch command {
case "search":
  guard args.count >= 5,
        let lat = Double(args[3]),
        let lon = Double(args[4]) else {
    emitJSON([PlaceResult]())
    exit(0)
  }
  let query = args[2]
  let req = MKLocalSearch.Request()
  req.naturalLanguageQuery = query
  req.region = MKCoordinateRegion(
    center: CLLocationCoordinate2D(latitude: lat, longitude: lon),
    span: MKCoordinateSpan(latitudeDelta: 1.5, longitudeDelta: 1.5)
  )
  var done = false
  var results: [PlaceResult] = []
  MKLocalSearch(request: req).start { resp, _ in
    if let items = resp?.mapItems {
      for (idx, item) in items.prefix(8).enumerated() {
        let c = extractCoord(item)
        results.append(PlaceResult(
          name: item.name ?? query,
          address: extractAddress(item),
          lat: c.latitude,
          lon: c.longitude,
          category: mapCategory(item.pointOfInterestCategory),
          rank: idx + 1
        ))
      }
    }
    done = true
  }
  runUntilDone({ done }, timeout: 8.0)
  emitJSON(results)

case "nearby":
  guard args.count >= 6,
        let lat = Double(args[2]),
        let lon = Double(args[3]),
        let latDelta = Double(args[4]),
        let lonDelta = Double(args[5]) else {
    emitJSON([PlaceResult]())
    exit(0)
  }
  let zoom = args.count >= 7 ? (Double(args[6]) ?? 13.0) : 13.0
  let region = MKCoordinateRegion(
    center: CLLocationCoordinate2D(latitude: lat, longitude: lon),
    span: MKCoordinateSpan(
      latitudeDelta: max(0.004, min(latDelta, 1.5)),
      longitudeDelta: max(0.004, min(lonDelta, 1.5))
    )
  )
  let req = MKLocalPointsOfInterestRequest(coordinateRegion: region)
  if zoom < 14.0 {
    req.pointOfInterestFilter = MKPointOfInterestFilter(including: [
      .airport, .publicTransport, .park, .nationalPark, .museum,
      .university, .stadium, .theater, .hospital, .zoo, .aquarium, .amusementPark, .beach
    ])
  }
  var done = false
  var results: [PlaceResult] = []
  MKLocalSearch(request: req).start { resp, _ in
    if let items = resp?.mapItems {
      for (idx, item) in items.prefix(25).enumerated() {
        guard let name = item.name, !name.isEmpty else { continue }
        let c = extractCoord(item)
        results.append(PlaceResult(
          name: name,
          address: extractAddress(item),
          lat: c.latitude,
          lon: c.longitude,
          category: mapCategory(item.pointOfInterestCategory),
          rank: idx + 1
        ))
      }
    }
    done = true
  }
  runUntilDone({ done }, timeout: 6.0)
  emitJSON(results)

case "reverse":
  guard args.count >= 4,
        let lat = Double(args[2]),
        let lon = Double(args[3]) else {
    emitJSON([PlaceResult]())
    exit(0)
  }
  let loc = CLLocation(latitude: lat, longitude: lon)
  var done = false
  var results: [PlaceResult] = []
  CLGeocoder().reverseGeocodeLocation(loc) { placemarks, _ in
    if let pm = placemarks?.first {
      let name = pm.name ?? pm.subLocality ?? pm.locality ?? pm.administrativeArea ?? pm.country ?? ""
      let parts = [pm.subLocality, pm.locality, pm.administrativeArea, pm.country].compactMap { $0 }
      if !name.isEmpty {
        results.append(PlaceResult(
          name: name,
          address: parts.joined(separator: ", "),
          lat: lat,
          lon: lon,
          category: pm.locality != nil ? "city" : "neighborhood",
          rank: 1
        ))
      }
    }
    done = true
  }
  runUntilDone({ done }, timeout: 5.0)
  emitJSON(results)

case "directions":
  guard args.count >= 7,
        let olat = Double(args[2]),
        let olon = Double(args[3]),
        let dlat = Double(args[4]),
        let dlon = Double(args[5]) else {
    exit(1)
  }
  let modeStr = args[6].lowercased()
  let req = MKDirections.Request()
  req.source = MKMapItem(placemark: MKPlacemark(coordinate: CLLocationCoordinate2D(latitude: olat, longitude: olon)))
  req.destination = MKMapItem(placemark: MKPlacemark(coordinate: CLLocationCoordinate2D(latitude: dlat, longitude: dlon)))
  switch modeStr {
  case "walking": req.transportType = .walking
  case "transit": req.transportType = .transit
  default: req.transportType = .automobile
  }

  var done = false
  var output: DirectionsResult? = nil
  MKDirections(request: req).calculate { resp, _ in
    if let route = resp?.routes.first {
      let count = route.polyline.pointCount
      var coords = Array(repeating: CLLocationCoordinate2D(latitude: 0, longitude: 0), count: count)
      route.polyline.getCoordinates(&coords, range: NSRange(location: 0, length: count))
      // Downsample very long polylines to keep JSON fast
      let step = max(1, count / 400)
      var pts: [PointCoord] = []
      var i = 0
      while i < coords.count {
        pts.append(PointCoord(lat: coords[i].latitude, lon: coords[i].longitude))
        i += step
      }
      if let last = coords.last {
        pts.append(PointCoord(lat: last.latitude, lon: last.longitude))
      }
      output = DirectionsResult(
        distanceMeters: route.distance,
        durationSeconds: route.expectedTravelTime,
        summary: route.name,
        geometry: pts
      )
    }
    done = true
  }
  runUntilDone({ done }, timeout: 9.0)
  if let out = output {
    emitJSON(out)
  } else {
    print("null")
  }

default:
  fputs("Unknown command: \(command)\n", stderr)
  exit(1)
}
